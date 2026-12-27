plugins {
    id("com.android.application")
}

android {
    namespace = "io.github.nidllah.hubba"
    compileSdk = 36

    defaultConfig {
        applicationId = "io.github.nidllah.hubba"
        minSdk = 29
        // 37 needs the person's permission for the local network (ACCESS_LOCAL_NETWORK).
        targetSdk = 36
        versionCode = (findProperty("build") as String?)?.toInt() ?: 1
        // The app's own, not the desktop's. Raised by hand before it is published.
        versionName = "0.2.0"
    }
    buildTypes {
        release {
            // With whatever key the machine that builds it makes up: enough to try it.
            signingConfig = signingConfigs.getByName("debug")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    lint {
        abortOnError = true
        textReport = true
        // The newest Android is a decision (see targetSdk), and hubba is in English only.
        disable += listOf("OldTargetApi", "GradleDependency", "SetTextI18n")
    }
}
