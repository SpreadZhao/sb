plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

abstract class BuildRust : Exec() {
    @get:OutputDirectory abstract val jniLibs: DirectoryProperty
    @get:OutputDirectory abstract val assets: DirectoryProperty
}

val buildRust = tasks.register<BuildRust>("buildRust") {
    jniLibs.set(layout.buildDirectory.dir("generated/rust/jniLibs"))
    assets.set(layout.buildDirectory.dir("generated/rust/assets"))
    // Let Cargo decide whether the native library needs rebuilding.
    outputs.upToDateWhen { false }
    workingDir(rootProject.projectDir)
    commandLine("bash", "native/build", jniLibs.get().asFile.absolutePath, assets.get().asFile.absolutePath)
}

androidComponents.onVariants { variant ->
    variant.sources.jniLibs?.addGeneratedSourceDirectory(buildRust, BuildRust::jniLibs)
    variant.sources.assets?.addGeneratedSourceDirectory(buildRust, BuildRust::assets)
}

android {
    namespace = "me.spreadzhao.sb"
    compileSdk = 36
    buildToolsVersion = "36.1.0"
    ndkVersion = "27.0.12077973"

    defaultConfig {
        applicationId = namespace
        minSdk = 30
        targetSdk = 36
        versionCode = 10
        versionName = "0.9"
        testInstrumentationRunner = "me.spreadzhao.sb.QuerySmokeTest"
        ndk { abiFilters += "arm64-v8a" }
    }
    if (providers.gradleProperty("webdav").orNull == "true") {
        sourceSets.getByName("release").manifest.srcFile("src/webdav/AndroidManifest.xml")
        sourceSets.getByName("debug").manifest.srcFile("src/webdav/AndroidManifest.xml")
    }
    buildFeatures { compose = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    packaging { jniLibs.useLegacyPackaging = true }
    // Match the original CLI build key even when AGP follows XDG_CONFIG_HOME.
    signingConfigs.named("debug") {
        val previous = File(System.getProperty("user.home"), ".android/debug.keystore")
        if (previous.isFile) storeFile = previous
    }
    buildTypes {
        debug { applicationIdSuffix = ".debug" }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.getByName("debug")
        }
    }
}

dependencies {
    // Compose and Kotlin are already supplied by the app.
    implementation("net.engawapg.lib:zoomable-android:2.11.1") { isTransitive = false }
    implementation("com.caverock:androidsvg-aar:1.4")
    implementation("io.github.erweixin:ratex-android:0.1.16")
    implementation(platform("androidx.compose:compose-bom:2026.06.00"))
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.core:core-ktx:1.18.0")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.ui:ui")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
}
