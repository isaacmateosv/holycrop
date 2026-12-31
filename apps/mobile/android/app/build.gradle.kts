plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val repoRoot = rootDir.resolve("../../..").canonicalFile
val ndk = "28.2.13676358"

android {
    namespace = "com.holycrop.mobile"
    compileSdk {
        version = release(37) { minorApiLevel = 1 }
    }
    ndkVersion = ndk
    defaultConfig {
        applicationId = "com.holycrop.mobile"
        minSdk = 29
        targetSdk = 36
        versionCode = 1
        versionName = "0.2.2"
        // The prebuilt ONNX Runtime and practically every phone since 2017 are 64-bit ARM.
        ndk { abiFilters += "arm64-v8a" }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures { compose = true }
    lint { warningsAsErrors = false }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.11.1")
    implementation("androidx.camera:camera-camera2:1.7.0")
    implementation("androidx.camera:camera-lifecycle:1.7.0")
}

// The Rust engine, compiled by the same script the iPhone app uses.
androidComponents {
    onVariants { variant ->
        val profile = if (variant.buildType == "release") "release" else "debug"
        val task = tasks.register<BuildEngine>("build${variant.name.replaceFirstChar(Char::uppercase)}Engine") {
            root.set(repoRoot.path)
            this.profile.set(profile)
            ndkFolder.set(sdkComponents.sdkDirectory.map { it.dir("ndk/$ndk").asFile.path })
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(task, BuildEngine::output)
    }
}

abstract class BuildEngine @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:Input abstract val root: Property<String>
    @get:Input abstract val profile: Property<String>
    @get:Input abstract val ndkFolder: Property<String>
    @get:OutputDirectory abstract val output: DirectoryProperty

    init {
        // Cargo knows best what changed.
        outputs.upToDateWhen { false }
    }

    @TaskAction
    fun build() {
        exec.exec {
            environment("ANDROID_NDK_HOME", ndkFolder.get())
            commandLine(
                "${root.get()}/scripts/build-mobile-rust.sh", "aarch64-linux-android", profile.get(),
                output.get().file("arm64-v8a/libholycrop_mobile.so").asFile.path,
            )
        }
    }
}
