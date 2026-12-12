// The plugin's Android library. tauri-build finds it through the crate's
// `links` key and adds it to the app's Gradle build as a module of its own
// (`gen/android/tauri.settings.gradle`), so this file is all the build there
// is for it; `:tauri-android` is Tauri's own library, copied into
// `.tauri/tauri-api` by the crate's build script.
//
// Versions follow the app module (`crates/jatayu-app/gen/android`): AGP
// 8.11 and the Kotlin Gradle plugin 1.9.25, compileSdk 36, minSdk 26.
// Health Connect stays at 1.1.0 -- 1.2 needs compileSdk 37 and AGP 9.1.
// Nothing here uses WorkManager: the phone does its work while the app's
// process lives (the guard's foreground service keeps it alive), and only
// Rust talks to the computer.

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "app.jatayu.phone"
    compileSdk = 36

    defaultConfig {
        minSdk = 26
        consumerProguardFiles("consumer-rules.pro")
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    kotlinOptions {
        jvmTarget = "1.8"
    }
    testOptions {
        // `Limits` and `Usage` are tested on the JVM, where android.jar is
        // only stubs; nothing they test calls into it, and what does
        // (logging, say) answers a default rather than throwing.
        unitTests.isReturnDefaultValues = true
    }
}

dependencies {
    implementation(project(":tauri-android"))
    // Tauri's Plugin and Invoke name Jackson's types in their signatures
    // (the plugin itself never uses them); tauri-android brings Jackson at
    // run time, so it is needed here only to compile against them.
    compileOnly("com.fasterxml.jackson.core:jackson-databind:2.15.3")
    implementation("androidx.core:core-ktx:1.13.1")
    implementation("androidx.appcompat:appcompat:1.7.1")
    // ComponentActivity, the back callback and ActivityResult; the same
    // version the app module uses.
    implementation("androidx.activity:activity:1.10.1")
    // The app lock's prompt (fingerprint, face or the screen lock); 1.1.0 is
    // the stable line, and the one that takes BIOMETRIC_WEAK or
    // DEVICE_CREDENTIAL on every API level. FragmentActivity comes with
    // appcompat above.
    implementation("androidx.biometric:biometric:1.1.0")
    implementation("androidx.health.connect:connect-client:1.1.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.7.3")
    testImplementation("junit:junit:4.13.2")
    // Android's org.json is a stub under JVM tests; the limits arrive as
    // JSON, so the tests need the real thing.
    testImplementation("org.json:json:20240303")
    // `SpeechDeviceTest`, on a phone or an emulator.
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test:rules:1.6.1")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
}
