plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.ifeanyiibekie.tungstate.purchases"
    compileSdk = 36

    defaultConfig {
        minSdk = 24

    }

    buildTypes {
        release {
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    kotlinOptions {
        jvmTarget = "1.8"
    }
}

dependencies {
    // 10.x, not 11: 11 is built with Kotlin 2.2, which the app's Kotlin 1.9
    // cannot read. 10.x is Kotlin 2.0 and Play Billing 8, which Play requires.
    implementation("com.revenuecat.purchases:purchases:10.30.6")
    implementation(project(":tauri-android"))
}
