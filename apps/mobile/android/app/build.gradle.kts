import java.util.Base64
import java.util.Properties
import java.net.URI
import org.gradle.api.GradleException

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

val signingPropertiesFile = rootProject.file("key.properties")
val signingProperties = Properties().apply {
    if (signingPropertiesFile.exists()) {
        signingPropertiesFile.reader().use { load(it) }
    }
}

// Memes on means another app (ADR-069): its own ID and name follow from the Dart define, in every
// build type, so a build with Memes can never carry the identity of Relay.
val defines = (project.findProperty("dart-defines") as? String).orEmpty()
    .split(',')
    .filter { it.isNotBlank() }
    .map { String(Base64.getDecoder().decode(it.trim()), Charsets.UTF_8) }

val memes = defines.filter { it.substringBefore('=') == "RELAY_TASTE" }
    .also { if (it.size > 1) throw GradleException("RELAY_TASTE is defined more than once") }
    .any { it == "RELAY_TASTE=true" }

fun updateDefine(key: String): String {
    val entries = defines.filter { it.substringBefore('=') == key }
    if (entries.size > 1) throw GradleException("$key is defined more than once")
    return entries.firstOrNull()?.substringAfter('=', "").orEmpty()
}
fun validHttps(value: String): Boolean = try {
    val uri = URI(value)
    uri.scheme == "https" && !uri.host.isNullOrEmpty() && uri.userInfo == null && uri.fragment == null
} catch (_: Exception) { false }
val updateUrl = updateDefine("RELAY_UPDATE_URL")
val updateDownloads = updateDefine("RELAY_UPDATE_DOWNLOADS")
if (updateUrl.isEmpty() != updateDownloads.isEmpty() ||
    (updateUrl.isNotEmpty() && (memes || !validHttps(updateUrl) ||
        !validHttps(updateDownloads) || URI(updateDownloads).query != null || !updateDownloads.endsWith("/") ||
        updateDownloads.any { it == '"' || it == '\\' || it.isISOControl() }))) {
    throw GradleException("Invalid update build settings")
}

android {
    namespace = "dev.relay.app"
    buildFeatures { buildConfig = true }
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        applicationId = "dev.relay.app"
        buildConfigField("String", "RELAY_UPDATE_DOWNLOADS", "\"$updateDownloads\"")
        // You can update the following values to match your application needs.
        // For more information, see: https://flutter.dev/to/review-gradle-config.
        minSdk = flutter.minSdkVersion
        targetSdk = flutter.targetSdkVersion
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
        if (memes) applicationIdSuffix = ".taste"
        manifestPlaceholders["appLabel"] = if (memes) "Relay Taste" else "Relay"
    }

    signingConfigs {
        if (signingPropertiesFile.exists()) {
            create("release") {
                storeFile = rootProject.file(signingProperties.getProperty("storeFile"))
                storePassword = signingProperties.getProperty("storePassword")
                keyAlias = signingProperties.getProperty("keyAlias")
                keyPassword = signingProperties.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            // ADR-033: local releases work without owner signing credentials.
            signingConfig = signingConfigs.getByName(
                if (signingPropertiesFile.exists()) "release" else "debug"
            )
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}

dependencies {
    testImplementation("junit:junit:4.13.2")
}
