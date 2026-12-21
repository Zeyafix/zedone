package app.zedone.local

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.ImageFormat
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.view.Surface
import java.util.concurrent.atomic.AtomicBoolean

class QrCameraBridge {
    private val lock = Any()
    private val mainHandler = Handler(Looper.getMainLooper())
    private var thread: HandlerThread? = null
    private var bgHandler: Handler? = null
    private var cameraDevice: CameraDevice? = null
    private var captureSession: CameraCaptureSession? = null
    private var imageReader: ImageReader? = null
    private var activeGeneration: Long = 0L
    private var lastFrameMs: Long = 0L

    private fun ensureHandler(): Handler {
        val existing = bgHandler
        if (existing != null && thread?.isAlive == true) return existing
        val nextThread = HandlerThread("zedone-qr-camera").apply { start() }
        val nextHandler = Handler(nextThread.looper)
        thread = nextThread
        bgHandler = nextHandler
        return nextHandler
    }

    private fun reportErrorIfActive(generation: Long, onError: (Long) -> Unit) {
        val active = synchronized(lock) { activeGeneration == generation }
        if (active) {
            onError(generation)
        }
    }

    @SuppressLint("MissingPermission")
    fun start(
        context: Context,
        generation: Long,
        previewSurface: Surface?,
        onFrame: (Long, ByteArray, Int, Int, Int) -> Unit,
        onError: (Long) -> Unit,
    ) {
        synchronized(lock) {
            activeGeneration = generation
            lastFrameMs = 0L
        }
        val handler = ensureHandler()
        handler.post {
            synchronized(lock) {
                if (activeGeneration != generation) return@post
                releaseLocked()
            }
            try {
                val manager = context.getSystemService(Context.CAMERA_SERVICE) as? CameraManager
                if (manager == null) {
                    reportErrorIfActive(generation, onError)
                    return@post
                }
                val cameraId = selectCameraId(manager)
                if (cameraId == null) {
                    reportErrorIfActive(generation, onError)
                    return@post
                }
                val reader = ImageReader.newInstance(640, 480, ImageFormat.YUV_420_888, 2)
                reader.setOnImageAvailableListener({ r ->
                    val image = try {
                        r.acquireLatestImage()
                    } catch (_: Exception) {
                        null
                    } ?: return@setOnImageAvailableListener
                    try {
                        val now = SystemClock.uptimeMillis()
                        val shouldDecode = synchronized(lock) {
                            if (activeGeneration == generation && now - lastFrameMs >= 90L) {
                                lastFrameMs = now
                                true
                            } else {
                                false
                            }
                        }
                        if (shouldDecode && image.planes.isNotEmpty()) {
                            val plane = image.planes[0]
                            val buf = plane.buffer
                            val bytes = ByteArray(buf.remaining())
                            buf.get(bytes)
                            onFrame(generation, bytes, image.width, image.height, plane.rowStride)
                        }
                    } finally {
                        image.close()
                    }
                }, handler)
                synchronized(lock) {
                    if (activeGeneration != generation) {
                        reader.close()
                        return@post
                    }
                    imageReader = reader
                }
                manager.openCamera(
                    cameraId,
                    object : CameraDevice.StateCallback() {
                        override fun onOpened(camera: CameraDevice) {
                            val valid = synchronized(lock) {
                                if (activeGeneration != generation) {
                                    false
                                } else {
                                    cameraDevice = camera
                                    true
                                }
                            }
                            if (!valid) {
                                try {
                                    camera.close()
                                } catch (_: Exception) {
                                }
                                return
                            }
                            createSession(camera, reader, previewSurface, generation, handler, onError)
                        }

                        override fun onDisconnected(camera: CameraDevice) {
                            synchronized(lock) {
                                if (cameraDevice === camera) cameraDevice = null
                            }
                            try {
                                camera.close()
                            } catch (_: Exception) {
                            }
                            reportErrorIfActive(generation, onError)
                        }

                        override fun onError(camera: CameraDevice, error: Int) {
                            synchronized(lock) {
                                if (cameraDevice === camera) cameraDevice = null
                            }
                            try {
                                camera.close()
                            } catch (_: Exception) {
                            }
                            reportErrorIfActive(generation, onError)
                        }
                    },
                    handler,
                )
            } catch (_: Exception) {
                reportErrorIfActive(generation, onError)
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun createSession(
        camera: CameraDevice,
        reader: ImageReader,
        previewSurface: Surface?,
        generation: Long,
        handler: Handler,
        onError: (Long) -> Unit,
    ) {
        try {
            val targets = ArrayList<Surface>()
            targets.add(reader.surface)
            if (previewSurface != null && previewSurface.isValid) {
                targets.add(previewSurface)
            }
            camera.createCaptureSession(
                targets,
                object : CameraCaptureSession.StateCallback() {
                    override fun onConfigured(session: CameraCaptureSession) {
                        val ok = synchronized(lock) {
                            if (activeGeneration != generation) {
                                false
                            } else {
                                captureSession = session
                                true
                            }
                        }
                        if (!ok) {
                            try {
                                session.close()
                            } catch (_: Exception) {
                            }
                            return
                        }
                        try {
                            val builder = camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
                            for (surface in targets) {
                                builder.addTarget(surface)
                            }
                            session.setRepeatingRequest(builder.build(), null, handler)
                        } catch (_: Exception) {
                            reportErrorIfActive(generation, onError)
                        }
                    }

                    override fun onConfigureFailed(session: CameraCaptureSession) {
                        reportErrorIfActive(generation, onError)
                    }
                },
                handler,
            )
        } catch (_: Exception) {
            reportErrorIfActive(generation, onError)
        }
    }

    private fun selectCameraId(manager: CameraManager): String? {
        val ids = manager.cameraIdList
        if (ids.isEmpty()) return null
        for (id in ids) {
            val facing = manager.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING)
            if (facing == CameraCharacteristics.LENS_FACING_BACK) return id
        }
        return ids[0]
    }

    fun stop(generation: Long, onStopped: (Long, Boolean) -> Unit) {
        val delivered = AtomicBoolean(false)
        val finish = { ok: Boolean ->
            if (delivered.compareAndSet(false, true)) {
                mainHandler.post { onStopped(generation, ok) }
            }
        }
        val watchdog = Runnable { finish(false) }
        mainHandler.postDelayed(watchdog, 5_000L)
        val handler = bgHandler
        val work = Runnable {
            val ok = try {
                synchronized(lock) {
                    activeGeneration = 0L
                    releaseLocked()
                }
                true
            } catch (_: Exception) {
                false
            }
            mainHandler.removeCallbacks(watchdog)
            finish(ok)
        }
        if (handler != null && thread?.isAlive == true) {
            handler.post(work)
        } else {
            work.run()
        }
    }

    fun shutdown() {
        synchronized(lock) {
            activeGeneration = 0L
            releaseLocked()
        }
        val oldThread = thread
        thread = null
        bgHandler = null
        oldThread?.quitSafely()
    }

    private fun releaseLocked() {
        try {
            captureSession?.stopRepeating()
        } catch (_: Exception) {
        }
        try {
            captureSession?.close()
        } catch (_: Exception) {
        }
        captureSession = null
        try {
            cameraDevice?.close()
        } catch (_: Exception) {
        }
        cameraDevice = null
        try {
            imageReader?.close()
        } catch (_: Exception) {
        }
        imageReader = null
    }
}
