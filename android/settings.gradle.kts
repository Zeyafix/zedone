pluginManagement {
    repositories {
        google()
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2/") }
        gradlePluginPortal()
    }
}

val sourceRoot = rootDir.toPath().resolve("..").normalize().toFile()
val commentCheck = providers.exec {
    workingDir(sourceRoot)
    commandLine("bun", java.io.File(sourceRoot, "scripts/source-comments.mjs").absolutePath)
    isIgnoreExitValue = true
}
val commentErrors = commentCheck.standardError.asText.get()
if (commentCheck.result.get().exitValue != 0) {
    throw GradleException("Source comment policy failed:\n$commentErrors")
}

rootProject.name = "zedone-android"
include(":app")
