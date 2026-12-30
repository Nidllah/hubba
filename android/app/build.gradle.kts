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
        versionCode = providers.gradleProperty("build").orNull?.toInt() ?: 1
        // The app's own, not the desktop's. Raised by hand before it is published.
        versionName = "0.5.0"

        // Only for the test (android/test/on_emulator.py): an older version, that finds its
        // update at a pretend GitHub on the computer it is tried from.
        val pretend = providers.gradleProperty("pretendGithub").orNull
        // (Written like this so that the workflow, which looks for the line above, finds only that.)
        val older = "0.0.1"
        if (pretend != null) versionName = older
        buildConfigField("String", "GITHUB", "\"${pretend ?: "https://api.github.com"}\"")
        manifestPlaceholders["cleartext"] = pretend != null
    }
    buildFeatures {
        buildConfig = true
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
