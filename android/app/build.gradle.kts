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
        versionCode = 2
        versionName = "0.2"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }
    buildFeatures { compose = true }
    sourceSets["main"].kotlin.srcDir("build/generated/kotlin")
    sourceSets["main"].jniLibs.srcDir("build/generated/jniLibs")
}
dependencies {
    implementation("org.unifiedpush.android:connector:3.3.6")
    implementation("androidx.work:work-runtime-ktx:2.10.1")
    implementation("net.java.dev.jna:jna:5.17.0@aar")
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.compose.material3:material3:1.3.2")
}
