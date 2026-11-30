import java.util.Properties
import groovy.json.JsonSlurper
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

val packageChannel = providers.environmentVariable("ZEDONE_PACKAGE_CHANNEL").orNull
val packageVersion = providers.environmentVariable("ZEDONE_PACKAGE_VERSION").orNull
val channelDefinitions = JsonSlurper().parse(rootProject.file("../../../../packaging/android/channels.json")) as Map<*, *>
val packageIdentity = packageChannel?.let {
    require(providers.environmentVariable("ZEDONE_PACKAGE_PLATFORM").orNull == "android")
    require(packageVersion != null)
    require(channelDefinitions.containsKey(it)) { "Unknown Android package channel" }
    channelDefinitions[it] as Map<*, *>
}
require(packageIdentity != null || packageVersion == null) { "Package version requires a channel" }

android {
    compileSdk = 37
    namespace = "app.zedone.local"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "true"
        applicationId = packageIdentity?.get("application_id") as? String ?: "app.zedone.local"
        testInstrumentationRunner = "app.zedone.local.SecretStoreInstrumentation"
        minSdk = 24
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
        if (packageIdentity != null) {
            require(packageVersion!!.matches(Regex("(0|[1-9]\\d*)\\.(0|[1-9]\\d*)\\.(0|[1-9]\\d*)\\.(0|[1-9]\\d*)")))
            val parts = packageVersion.split('.').map { it.toLong() }
            require(parts[0] <= 209 && parts[1] <= 99 && parts[2] <= 99 && parts[3] <= 999)
            val code = parts[0] * 10000000 + parts[1] * 100000 + parts[2] * 1000 + parts[3]
            require(code in 1..2100000000)
            require(versionCode?.toLong() == code) { "Tauri and package versionCode differ" }
            versionName = packageVersion
        }
        manifestPlaceholders["zedoneActivity"] = "app.zedone.local.MainActivity"
        manifestPlaceholders["zedoneName"] = packageIdentity?.get("name") as? String ?: "ZeDone"
    }
    buildTypes {
        getByName("debug") {
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            isDebuggable = false
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
}

apply(from = file("tauri.build.gradle.kts"))
