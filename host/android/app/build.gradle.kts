import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

val localProps = Properties().apply {
    val file = rootDir.resolve("local.properties")
    if (file.exists()) file.inputStream().use { load(it) }
}

val brand = providers.environmentVariable("LIT_BRAND").orElse("nina").get()
require(brand == "nina" || brand == "vannevar") { "LIT_BRAND must be nina or vannevar" }
val isNina = brand == "nina"
val brandName = if (isNina) "Nina" else "Vannevar"
val brandHost = if (isNina) "nina.family" else "app.vannevar.tech"
val brandAssets = rootDir.resolve("out/$brand/assets")

val buildNativeInputs = tasks.register<Exec>("buildNativeInputs") {
    workingDir = rootDir
    environment("LIT_BRAND", brand)
    val args = mutableListOf("./build-inputs.sh")
    if (properties["ninaSkipWeb"] == "1") args.add("--skip-web")
    if (properties["ninaSkipRust"] == "1") args.add("--skip-rust")
    commandLine(args)
    outputs.file(rootDir.resolve("out/jniLibs/arm64-v8a/libnina.so"))
    outputs.file(brandAssets.resolve("web/index.html"))
    // The script's inputs are the whole Rust and web trees, which Gradle
    // does not track. Without this, any APK after the first ships the old
    // web bundle and core as UP-TO-DATE. --skip-web / --skip-rust are the
    // way to reuse them on purpose.
    outputs.upToDateWhen { false }
}
if (properties["ninaSkipInputs"] != "1") {
    tasks.named("preBuild") { dependsOn(buildNativeInputs) }
}

android {
    namespace = "family.nina.app"
    compileSdk = 35

    defaultConfig {
        applicationId = if (isNina) "family.nina.app" else "tech.vannevar.app"
        testInstrumentationRunner = "family.nina.app.OperatorSmoke"
        minSdk = 31
        targetSdk = 35
        val abis = providers.environmentVariable("ANDROID_ABIS").orElse("arm64-v8a").get()
            .split(",").map { it.trim() }.filter { it.isNotEmpty() }
        ndk { abiFilters += abis }
        versionCode = 1
        versionName = "0.2.0"
        resValue("string", "app_name", brandName)
        resValue("string", "share_label", "$brandName Quick")
        resValue("string", "default_library", (properties["ninaLibrary"] as? String) ?: "https://$brandHost/library.json")
        manifestPlaceholders["app_host"] = brandHost
        manifestPlaceholders["app_icon"] = if (isNina) "@mipmap/ic_launcher" else "@mipmap/ic_launcher_vannevar"
        manifestPlaceholders["glasses_scheme"] = if (isNina) "ninaglassesapp" else "vannevarglassesapp"
        val developerMode = localProps.getProperty("mwdat_developer_mode", "true").toBoolean()
        manifestPlaceholders["mwdat_application_id"] = if (developerMode) "0" else localProps.getProperty("mwdat_application_id", "0")
        manifestPlaceholders["mwdat_client_token"] = if (developerMode) "0" else localProps.getProperty("mwdat_client_token", "0")
        buildConfigField("String", "NINA_RELAY_URL", "\"" + localProps.getProperty("nina_relay_url", "https://relay.vannevar.tech") + "\"")
    }

    buildTypes {
        getByName("debug") {
            if (project.hasProperty("isolatedDebug")) applicationIdSuffix = ".sandbox"
        }
    }

    sourceSets {
        getByName("main") {
            manifest.srcFile("AndroidManifest.xml")
            java.srcDirs("java")
            kotlin.srcDirs("../../glasses-android/app/src/main/java")
            res.srcDirs("res")
            assets.srcDirs(brandAssets)
            jniLibs.srcDirs("../out/jniLibs")
        }
    }

    buildFeatures {
        buildConfig = true
        compose = true
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    packaging { resources { excludes += setOf("META-INF/DEPENDENCIES") } }
}
kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.documentfile:documentfile:1.1.0")
    testImplementation("junit:junit:4.13.2")
    // The real org.json (public domain) for JVM tests: android.jar only stubs it.
    testImplementation("org.json:json:20250517")
    implementation("androidx.activity:activity:1.10.1")
    implementation("androidx.activity:activity-compose:1.10.1")
    // Full-app native Compose shell (Apache-2.0). Versions verified during Gradle sync.
    implementation(platform("androidx.compose:compose-bom:2025.05.00"))
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    // Push wake for calls. Both Apache-2.0: the UnifiedPush connector (it
    // decrypts RFC 8291 Web Push) and the embedded FCM distributor (a Web Push
    // endpoint from Google Play services when no other distributor is installed).
    implementation("org.unifiedpush.android:connector:3.3.6")
    implementation("org.unifiedpush.android:embedded-fcm-distributor:3.1.0")
    implementation("com.meta.wearable:mwdat-core:1.1.0")
    implementation("com.meta.wearable:mwdat-camera:1.1.0")
}

// The UnifiedPush connector depends on Tink for the JVM, and another library
// brings Tink for Android: the same classes twice. Use the Android build of
// the connector's version (Apache-2.0).
configurations.all {
    resolutionStrategy.dependencySubstitution {
        substitute(module("com.google.crypto.tink:tink"))
            .using(module("com.google.crypto.tink:tink-android:1.24.0"))
            .because("one Tink on Android")
    }
}
