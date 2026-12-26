plugins {
    id("com.android.application")
}

android {
    // The code's name. The app's name on the phone is `applicationId` below.
    namespace = "io.github.nidllah.hubba"
    compileSdk = 36

    defaultConfig {
        // Its own app: a real hubba for Android can be installed beside it later.
        applicationId = "io.github.nidllah.hubba.test"
        minSdk = 29
        // 37 needs the person's permission for the local network (ACCESS_LOCAL_NETWORK).
        targetSdk = 36
        versionCode = (findProperty("build") as String?)?.toInt() ?: 1
        versionName = "test $versionCode"
    }
    buildTypes {
        release {
            // A test app: signed with whatever key the machine that builds it makes up,
            // so a new one can't be installed over an old one. No key is kept anywhere.
            signingConfig = signingConfigs.getByName("debug")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    lint {
        abortOnError = true
        // The newest Android is a decision (see targetSdk), and the test app says little
        // enough to say it in the code.
        disable += listOf("OldTargetApi", "GradleDependency", "SetTextI18n")
    }
}
