import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import java.util.Properties

plugins {
    id("org.jetbrains.kotlin.plugin.compose")
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.serialization")
}

val keystoreProperties = Properties().apply {
    val propertiesFile = rootProject.file("keystore.properties")
    if (propertiesFile.isFile) {
        propertiesFile.inputStream().use { load(it) }
    }
}
fun releaseSigningValue(envName: String, propertyName: String): String? =
    (providers.environmentVariable(envName).orNull ?: keystoreProperties.getProperty(propertyName))
        ?.takeUnless { it.isBlank() }

val releaseStoreFile = releaseSigningValue("WRENAUDIO_KEYSTORE_PATH", "storeFile")
    ?.let { rootProject.file(it) }
val releaseStorePassword = releaseSigningValue("WRENAUDIO_KEYSTORE_PASSWORD", "storePassword")
val releaseKeyAlias = releaseSigningValue("WRENAUDIO_KEY_ALIAS", "keyAlias")
val releaseKeyPassword = releaseSigningValue("WRENAUDIO_KEY_PASSWORD", "keyPassword")
val hasReleaseSigning = listOf(releaseStoreFile, releaseStorePassword, releaseKeyAlias, releaseKeyPassword)
    .any { it != null }
if (hasReleaseSigning) {
    if (releaseStoreFile == null || releaseStorePassword == null ||
        releaseKeyAlias == null || releaseKeyPassword == null
    ) {
        throw GradleException("Release signing requires storeFile, storePassword, keyAlias, and keyPassword.")
    }
    if (releaseStoreFile?.isFile != true) {
        throw GradleException("Release signing storeFile must point to an existing keystore file.")
    }
}

android {
    ndkVersion = "27.2.12479018"
    externalNativeBuild {
        cmake {
            path = file("src/main/cpp/CMakeLists.txt")
            version = "3.22.1"
        }
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    namespace = "dev.wrenaudio.app"
    compileSdk = 35

    defaultConfig {
        externalNativeBuild {
            cmake {
                cppFlags += "-std=c++20"
                arguments += listOf("-DANDROID_STL=c++_static")
            }
        }
        applicationId = "dev.wrenaudio.app"
        minSdk = 29
        targetSdk = 35
        versionCode = 2
        versionName = "0.1.1"
        resourceConfigurations += listOf("en")
    }

    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }

    packaging {
        resources {
            excludes.removeAll(setOf("/META-INF/LICENSE", "/META-INF/LICENSE.txt",
                "/META-INF/NOTICE", "/META-INF/NOTICE.txt"))
            merges += setOf("META-INF/LICENSE*", "META-INF/NOTICE*")
            excludes += setOf(
                "org/bouncycastle/pqc/**",
                "org/bouncycastle/x509/**",
                "META-INF/services/java.security.Provider",
                "META-INF/versions/**",
                "META-INF/*.version",
                "DebugProbesKt.bin",
                "kotlin-tooling-metadata.json",
                "kotlin/**.kotlin_builtins",
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    if (hasReleaseSigning) {
        signingConfigs.create("release") {
            storeFile = releaseStoreFile
            storePassword = releaseStorePassword
            keyAlias = releaseKeyAlias
            keyPassword = releaseKeyPassword
        }
    }

    buildTypes {
        debug {
            ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64") }
        }
        release {
            signingConfigs.findByName("release")?.let { signingConfig = it }
            ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a") }
            isMinifyEnabled = true
            isShrinkResources = true
            vcsInfo { include = false }
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-ktx:2.8.7")
    implementation(platform("androidx.compose:compose-bom:2025.02.00"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    implementation("androidx.camera:camera-camera2:1.4.1")
    implementation("androidx.camera:camera-lifecycle:1.4.1")
    implementation("androidx.camera:camera-view:1.4.1")
    implementation("com.google.zxing:core:3.5.3")
    implementation("org.bouncycastle:bcprov-jdk18on:1.79")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.7.3")
    testImplementation("junit:junit:4.13.2")
}
