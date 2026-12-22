pluginManagement {
    repositories {
        google()
        // Google's copy of Maven Central: Central answers 429 to the shared CI runner addresses.
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
        mavenCentral()
        // The Kotlin half of rustls-platform-verifier ships inside the Rust crate, not on Maven.
        maven {
            url = uri(rustlsPlatformVerifierMaven())
            metadataSources.artifact()
        }
    }
}

rootProject.name = "cinebox"
include(":app")

fun rustlsPlatformVerifierMaven(): File {
    val metadata = providers.exec {
        workingDir = rootDir.parentFile
        commandLine(
            "cargo", "metadata", "--format-version", "1",
            "--filter-platform", "aarch64-linux-android",
            "--manifest-path", "crates/internal/cinebox-android/Cargo.toml",
        )
    }.standardOutput.asText.get()

    val root = groovy.json.JsonSlurper().parseText(metadata) as Map<*, *>
    val verifier = (root["packages"] as List<*>)
        .filterIsInstance<Map<*, *>>()
        .first { it["name"] == "rustls-platform-verifier-android" }

    val manifest = File(verifier["manifest_path"] as String)
    return File(manifest.parentFile, "maven")
}
