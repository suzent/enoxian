pluginManagement {
    repositories {
        google()
        // Google's copy of Maven Central, which itself turns away busy
        // networks such as CI's with "Too Many Requests".
        maven("https://maven-central.storage-download.googleapis.com/maven2")
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        // Google's copy of Maven Central, which itself turns away busy
        // networks such as CI's with "Too Many Requests".
        maven("https://maven-central.storage-download.googleapis.com/maven2")
        mavenCentral()
    }
}
rootProject.name = "enoxian"
include(":app")
