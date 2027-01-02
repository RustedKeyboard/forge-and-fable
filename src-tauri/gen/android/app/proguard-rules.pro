# Keep Forge & Fable native Tauri v2 Android plugin and InvokeArg payload classes
-keep class com.forgeandfable.app.ForgeFableMobilePlugin { *; }
-keep class com.forgeandfable.app.SetSecretArgs { *; }
-keep class com.forgeandfable.app.KeyArgs { *; }
-keep class com.forgeandfable.app.DownloadGuardArgs { *; }
-keep class com.forgeandfable.app.MulticastLockArgs { *; }
-keep class com.forgeandfable.app.ProbeNativeArtArgs { *; }
-keep class com.forgeandfable.app.RunQnnArtArgs { *; }
-keep class com.forgeandfable.app.RemoveBgArgs { *; }
-keep class com.forgeandfable.app.art.** { *; }
-keep class com.google.ai.edge.litert.** { *; }
-keep class com.qualcomm.qti.** { *; }
-keep class org.tensorflow.lite.** { *; }
-dontwarn org.tensorflow.lite.Delegate
-keepattributes *Annotation*
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile