import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

/** `crates/docscan-android` を対応する CPU ごとにビルドして jniLibs の形に並べる。 */
abstract class CargoBuild @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    /** ABI の名前 → Rust のターゲット */
    @get:Input
    abstract val targets: MapProperty<String, String>

    @get:Input
    abstract val minSdk: Property<Int>

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    /** Cargo ワークスペース (リポジトリのルート) */
    @get:Internal
    abstract val workspace: DirectoryProperty

    @get:Internal
    abstract val ndk: DirectoryProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun build() {
        val os = System.getProperty("os.name").lowercase()
        val windows = "windows" in os
        val prebuilt = if (windows) "windows-x86_64" else if ("mac" in os) "darwin-x86_64" else "linux-x86_64"
        val clang = ndk.get().file("toolchains/llvm/prebuilt/$prebuilt/bin/clang" + if (windows) ".exe" else "").asFile
        val out = output.get().asFile
        out.deleteRecursively()
        targets.get().forEach { (abi, target) ->
            val name = target.uppercase().replace('-', '_')
            exec.exec {
                workingDir = workspace.get().asFile
                commandLine("cargo", "build", "--locked", "--release", "-p", "docscan-android", "--lib", "--target", target)
                environment("CARGO_TARGET_${name}_LINKER", clang.path)
                environment(
                    "CARGO_TARGET_${name}_RUSTFLAGS",
                    // 16 KB ページの端末でも読み込めるようにする
                    "-Clink-arg=--target=$target${minSdk.get()} -Clink-arg=-Wl,-z,max-page-size=16384",
                )
            }
            workspace.file("target/$target/release/libdocscan_android.so").get().asFile
                .copyTo(out.resolve("$abi/libdocscan_android.so"))
        }
    }
}

val minSdkVersion = 29

android {
    namespace = "dev.docscan"
    compileSdk = 36
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "dev.docscan"
        minSdk = minSdkVersion
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
    }
}

val cargoBuild = tasks.register<CargoBuild>("cargoBuild") {
    val root = rootProject.layout.projectDirectory.dir("..")
    targets.put("arm64-v8a", "aarch64-linux-android")
    targets.put("x86_64", "x86_64-linux-android")
    minSdk.set(minSdkVersion)
    workspace.set(root)
    sources.from(
        fileTree(root.dir("crates/docscan-core")),
        fileTree(root.dir("crates/docscan-android")),
        root.file("Cargo.toml"),
        root.file("Cargo.lock"),
    )
    ndk.set(androidComponents.sdkComponents.ndkDirectory)
}

androidComponents {
    onVariants { it.sources.jniLibs?.addGeneratedSourceDirectory(cargoBuild, CargoBuild::output) }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.03.01"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.camera:camera-camera2:1.6.2")
    implementation("androidx.camera:camera-lifecycle:1.6.2")
    implementation("androidx.camera:camera-view:1.6.2")
    implementation("androidx.core:core-ktx:1.18.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.10.0")

    testImplementation("junit:junit:4.13.2")
}
