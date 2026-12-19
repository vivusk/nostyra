import java.util.Properties
import java.security.MessageDigest
import java.util.zip.ZipFile
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

val signingEnvironment = listOf(
    "NOSTYRA_ANDROID_KEYSTORE",
    "NOSTYRA_ANDROID_KEYSTORE_PASSWORD",
    "NOSTYRA_ANDROID_KEY_ALIAS",
    "NOSTYRA_ANDROID_KEY_PASSWORD"
).associateWith { System.getenv(it)?.takeIf(String::isNotBlank) }
val hasSigningConfig = signingEnvironment.values.any { it != null }
require(!hasSigningConfig || signingEnvironment.values.all { it != null }) {
    "Set all four NOSTYRA_ANDROID_KEYSTORE, NOSTYRA_ANDROID_KEYSTORE_PASSWORD, " +
        "NOSTYRA_ANDROID_KEY_ALIAS and NOSTYRA_ANDROID_KEY_PASSWORD variables"
}

android {
    compileSdk = 37
    packaging.jniLibs.useLegacyPackaging = true
    namespace = "com.nostyra.launcher"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "com.nostyra.launcher"
        minSdk = 29
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    if (hasSigningConfig) {
        signingConfigs.create("nostyraRelease") {
            storeFile = file(signingEnvironment.getValue("NOSTYRA_ANDROID_KEYSTORE")!!)
            storePassword = signingEnvironment.getValue("NOSTYRA_ANDROID_KEYSTORE_PASSWORD")
            keyAlias = signingEnvironment.getValue("NOSTYRA_ANDROID_KEY_ALIAS")
            keyPassword = signingEnvironment.getValue("NOSTYRA_ANDROID_KEY_PASSWORD")
        }
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            if (hasSigningConfig) {
                signingConfig = signingConfigs.getByName("nostyraRelease")
            }
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("com.google.android.gms:play-services-auth:22.0.0")
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))

// Cores are pinned as archives so every Android package uses the same artifacts.
val coreArchives = mapOf(
    "genesis_plus_gx" to "1532554edb1fb54af7677cb339f26a1b496407d16ad807ac0aadc774a1bdd357",
    "handy" to "cf7fe69cba3b5f71cf3927c8b77a2afdcf1851f18dc0b1f250f31e2a4cf9bfdc",
    "mgba" to "88fed36690195c09aea63357195988fe846386765edb69e22c0c9646775db6e8",
    "mesen" to "2eec413e34f773c779077a8519067b33ffcd928cdab9b296a674a769280e1b53",
    "pcsx-rearmed" to "3c5bce71de5e89647db89daf071e58a5c33929119c3ceb063b65b0a672477025",
    "prosystem" to "0e8089aa874d6507b2b72bf3ca43f9e86be6a0dadc999ebe56800eb2e52eb939",
    "snes9x" to "cca14a6cd2b11cdec39086b3ca489d40234b6e33acfdac1270c157e619011c8c",
    "stella" to "89275e617420ed8f9f7a73283c99d318aaf20845dd6a62732be9bba5970a7992",
)
val coreOutput = layout.buildDirectory.dir("generated/nostyraCores")
val unpackCores by tasks.registering {
    notCompatibleWithConfigurationCache("Extracts pinned core archives")
    inputs.property("coreChecksums", coreArchives)
    inputs.files(coreArchives.keys.map { file("cores/$it.zip") })
    outputs.dir(coreOutput)
    doLast {
        val target = coreOutput.get().dir("arm64-v8a").asFile
        check(target.deleteRecursively()) { "Cannot clear the generated Android cores" }
        target.mkdirs()
        coreArchives.forEach { (name, expected) ->
            val archive = file("cores/$name.zip")
            val digest = MessageDigest.getInstance("SHA-256").digest(archive.readBytes())
                .joinToString("") { "%02x".format(it) }
            require(digest == expected) { "Core archive checksum mismatch: $name" }
            ZipFile(archive).use { zip ->
                val entry = zip.getEntry("${name}_libretro_android.so") ?: error("Core missing: $name")
                zip.getInputStream(entry).use { source -> target.resolve("libnostyra_${name}.so").outputStream().use { source.copyTo(it) } }
            }
        }
    }
}
android.sourceSets.getByName("main").jniLibs.srcDir(coreOutput.get().asFile)
tasks.named("preBuild").configure { dependsOn(unpackCores) }

val coreNotices by tasks.registering(Sync::class) {
    from(layout.projectDirectory.dir("cores")) {
        include("NOTICE.txt", "LICENSE-*.txt")
    }
    from(layout.projectDirectory.file("../../../../../../LICENSE")) {
        rename { "LICENSE-Nostyra.txt" }
    }
    into(layout.buildDirectory.dir("generated/coreNotices"))
}
android.sourceSets.getByName("main").assets.srcDir(layout.buildDirectory.dir("generated/coreNotices").get().asFile)
tasks.named("preBuild").configure { dependsOn(coreNotices) }

// Instrumentation exercises the packaged cores with the project's test ROMs.
val testRomAssets by tasks.registering(Copy::class) {
    from(layout.projectDirectory.dir("../../../../../../test-assets/saves/android-legacy")) { into("saves") }
    from(layout.projectDirectory.dir("../../../../../../test-assets/states")) { into("states") }
    from(layout.projectDirectory.dir("../../../../../../test-assets/roms")) {
        include(listOf("nes", "sfc", "gb", "gbc", "gba", "gen", "sms", "gg", "sg", "a26", "a78", "lnx")
            .map { "nostyra-test.$it" })
        include("nostyra-test-psx.cue", "nostyra-test-psx.bin")
    }
    from(layout.projectDirectory.dir("../../../../../../test-assets/achievements")) {
        include("nes/achievementsets.json", "snes/achievementsets.json", "gba/achievementsets.json", "genesis/achievementsets.json", "sms/achievementsets.json")
        include("nes/game-hash.txt", "snes/game-hash.txt", "gba/game-hash.txt", "genesis/game-hash.txt", "sms/game-hash.txt")
        into("achievements")
    }
    into(layout.buildDirectory.dir("generated/androidTestRom"))
}
android.sourceSets.getByName("androidTest").assets.srcDir(layout.buildDirectory.dir("generated/androidTestRom").get().asFile)
tasks.named("preBuild").configure { dependsOn(testRomAssets) }
