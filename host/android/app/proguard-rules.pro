-keep class exact.app.Module { <init>(); }

# The app's Kotlin hatches are made by name (dev.exact.canvas.HatchReader).
-keep class exact.app.Hatches { <init>(); }

# The optional app module roster is resolved at its first native view.
-keep class exact.app.Modules { <init>(); }

# The roster of the modules' implementations the APK carries (dev.exact.canvas.Extensions).
-keep class exact.app.ExactExtensions { <init>(); }

# The faced tools' AppFunctions ids, read by name (dev.exact.canvas.Tools).
-keep class exact.app.ExactToolFunctions { <init>(); }

# ML Kit discovers these constructors through firebase-components' manifest metadata.
-keep class * implements com.google.firebase.components.ComponentRegistrar { <init>(); }
