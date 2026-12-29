import groovy.json.JsonSlurper
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val packageChannel = providers.environmentVariable("ZEDONE_PACKAGE_CHANNEL").orNull
val packageVersion = providers.environmentVariable("ZEDONE_PACKAGE_VERSION").orNull
val selectedAbi = providers.environmentVariable("ZEDONE_ANDROID_ABI").orNull
val channelDefinitions = JsonSlurper().parse(rootProject.file("../packaging/android/channels.json")) as Map<*, *>
val packageIdentity = packageChannel?.let {
    require(providers.environmentVariable("ZEDONE_PACKAGE_PLATFORM").orNull == "android")
    require(packageVersion != null)
    require(channelDefinitions.containsKey(it)) { "Unknown Android package channel" }
    channelDefinitions[it] as Map<*, *>
}
require(packageIdentity != null || packageVersion == null) { "Package version requires a channel" }

val computedVersionCode = if (packageIdentity != null) {
    require(packageVersion!!.matches(Regex("(0|[1-9]\\d*)\\.(0|[1-9]\\d*)\\.(0|[1-9]\\d*)\\.(0|[1-9]\\d*)")))
    val parts = packageVersion.split('.').map { it.toLong() }
    require(parts[0] <= 209 && parts[1] <= 99 && parts[2] <= 99 && parts[3] <= 999)
    val code = parts[0] * 10000000 + parts[1] * 100000 + parts[2] * 1000 + parts[3]
    require(code in 1..2100000000)
    code.toInt()
} else {
    1
}

android {
    compileSdk = 37
    buildToolsVersion = "37.0.0"
    namespace = "app.zedone.local"

    defaultConfig {
        applicationId = packageIdentity?.get("application_id") as? String ?: "app.zedone.local"
        testInstrumentationRunner = "app.zedone.local.SecretStoreInstrumentation"
        minSdk = 24
        targetSdk = 37
        versionCode = computedVersionCode
        versionName = packageVersion ?: "1.0"
        manifestPlaceholders["usesCleartextTraffic"] = "true"
        manifestPlaceholders["zedoneActivity"] = "app.zedone.local.MainActivity"
        manifestPlaceholders["zedoneName"] = packageIdentity?.get("name") as? String ?: "ZeDone"
        if (!selectedAbi.isNullOrBlank()) {
            ndk {
                abiFilters.add(selectedAbi)
            }
        }
    }

    buildTypes {
        getByName("debug") {
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            isDebuggable = false
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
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

    sourceSets {
        getByName("main") {
            jniLibs.srcDirs("src/main/jniLibs")
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

dependencies {
}
