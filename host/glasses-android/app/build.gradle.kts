import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val localProps = Properties().apply {
    val file = rootDir.resolve("local.properties")
    if (file.exists()) file.inputStream().use { load(it) }
}

android {
    namespace = "family.nina.glassesbridge"
    compileSdk = 35

    defaultConfig {
        applicationId = "family.nina.glassesbridge"
        minSdk = 31
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
        val developerMode = localProps.getProperty("mwdat_developer_mode", "true").toBoolean()
        manifestPlaceholders["mwdat_application_id"] =
            if (developerMode) "0" else localProps.getProperty("mwdat_application_id", "0")
        manifestPlaceholders["mwdat_client_token"] =
            if (developerMode) "0" else localProps.getProperty("mwdat_client_token", "0")
        buildConfigField(
            "String",
            "NINA_RELAY_URL",
            "\"" + localProps.getProperty("nina_relay_url", "") + "\"",
        )
    }

    buildFeatures { buildConfig = true }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

dependencies {
    implementation("androidx.activity:activity:1.10.1")
    implementation("com.meta.wearable:mwdat-core:1.1.0")
    implementation("com.meta.wearable:mwdat-camera:1.1.0")
}
