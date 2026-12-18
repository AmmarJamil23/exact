buildscript {
    // AGP 9's built-in Kotlin is 2.2; the reader is compiled with 2.4, as the benchmark that measured it compiles it.
    dependencies {
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.4.10")
        // Applied when the app uses Compose (app/build.gradle.kts, `-Pcompose=1`).
        classpath("org.jetbrains.kotlin:compose-compiler-gradle-plugin:2.4.10")
        // KSP, for the AppFunctions compiler, only when the app has a face whose doors name android
        // (app/build.gradle.kts, `-PappFunctions`): a build without one resolves none of it.
        if (providers.gradleProperty("appFunctions").isPresent) {
            classpath("com.google.devtools.ksp:symbol-processing-gradle-plugin:2.3.15")
        }
    }
}
plugins {
    id("com.android.application") version "9.4.1" apply false
    id("com.android.library") version "9.4.1" apply false
}
// An app's build keeps the root project's outputs (its problems report) in its own directory too (agent-android.mjs).
providers.gradleProperty("appBuildDir").orNull?.let { layout.buildDirectory = file("$it/root") }
