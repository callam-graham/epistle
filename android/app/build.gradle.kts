plugins {
    id("com.android.application") version "9.5.3"
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21"
}
android {
    namespace = "org.ruix.epistle"
    compileSdk = 36
    defaultConfig {
        applicationId = namespace
        minSdk = 28
        targetSdk = 36
        versionCode = 1
        versionName = "0.1"
        ndk { abiFilters += "arm64-v8a" }
    }
    buildFeatures { compose = true }
    sourceSets["main"].kotlin.srcDir("build/generated/kotlin")
    sourceSets["main"].jniLibs.srcDir("build/generated/jniLibs")
}
dependencies {
    implementation("net.java.dev.jna:jna:5.17.0@aar")
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.compose.material3:material3:1.3.2")
}
