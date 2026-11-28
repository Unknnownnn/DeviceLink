plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

val releaseKeystoreFile = providers.environmentVariable("ANDROID_KEYSTORE_FILE").orNull
val releaseKeystorePassword = providers.environmentVariable("ANDROID_KEYSTORE_PASSWORD").orNull
val releaseKeyAlias = providers.environmentVariable("ANDROID_KEY_ALIAS").orNull
val releaseKeyPassword = providers.environmentVariable("ANDROID_KEY_PASSWORD").orNull

android {
    namespace = "com.nexuslink.app"
    compileSdk = 35
    if (System.getenv("CI") == null) {
        ndkVersion = "30.0.16248370"
    }

    defaultConfig {
        applicationId = "com.nexuslink.app"
        minSdk = 26
        targetSdk = 35
        versionCode = providers.environmentVariable("ANDROID_VERSION_CODE").orElse("2000000").get().toInt()
        versionName = providers.environmentVariable("ANDROID_VERSION_NAME").orElse("2.0.0").get()
    }

    signingConfigs {
        create("release") {
            storeFile = releaseKeystoreFile?.let { file(it) }
            storePassword = releaseKeystorePassword
            keyAlias = releaseKeyAlias
            keyPassword = releaseKeyPassword
        }
    }

    buildTypes {
        release {
            if (releaseKeystoreFile != null) {
                signingConfig = signingConfigs.getByName("release")
            }
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    sourceSets {
        getByName("main") {
            jniLibs.srcDirs("src/main/jniLibs")
        }
    }
}

val cargoExe = run {
    val userCargo = File(System.getProperty("user.home"), ".cargo/bin/cargo.exe")
    if (userCargo.exists()) userCargo.absolutePath else "cargo"
}

tasks.register<Exec>("buildRustAndroid") {
    group = "rust"
    description = "Compile devicelink-android Rust library for Android ABIs via cargo-ndk"
    workingDir = rootDir.parentFile
    val ndkHome = System.getenv("ANDROID_NDK_HOME")
        ?: try { android.ndkDirectory.absolutePath } catch (_: Exception) {
            File(android.sdkDirectory, "ndk/30.0.16248370").absolutePath
        }
    environment("ANDROID_NDK_HOME", ndkHome)
    commandLine(
        cargoExe, "ndk",
        "-t", "arm64-v8a",
        "-t", "armeabi-v7a",
        "-t", "x86_64",
        "-o", file("src/main/jniLibs").absolutePath,
        "build", "-p", "devicelink-android", "--release"
    )
}

tasks.named("preBuild") {
    dependsOn("buildRustAndroid")
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.activity.compose)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.ui)
    implementation(libs.androidx.ui.graphics)
    implementation(libs.androidx.ui.tooling.preview)
    implementation(libs.androidx.material3)
    implementation(libs.androidx.material.icons.extended)
    implementation(libs.kotlinx.coroutines.android)

    implementation(libs.androidx.camera.core)
    implementation(libs.androidx.camera.camera2)
    implementation(libs.androidx.camera.lifecycle)
    implementation(libs.androidx.camera.view)
    implementation(libs.mlkit.barcode.scanning)
    implementation(libs.guava)

    debugImplementation(libs.androidx.ui.tooling)
}
