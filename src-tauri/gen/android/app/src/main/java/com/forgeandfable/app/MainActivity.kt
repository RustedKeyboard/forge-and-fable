package com.forgeandfable.app

import android.graphics.Color
import android.os.Bundle
import android.system.Os
import android.util.Log
import android.webkit.WebView
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.util.Locale

class MainActivity : TauriActivity() {
  private var webViewRef: WebView? = null
  private var latestInsetsJs: String? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    val nativeLibDir = applicationContext.applicationInfo.nativeLibraryDir
    val vendorDspPaths = "/odm/lib/rfsa/adsp;/vendor/lib/rfsa/adsp;/system/lib/rfsa/adsp;/system/vendor/lib/rfsa/adsp;/dsp"
    Os.setenv("ADSP_LIBRARY_PATH", "$nativeLibDir;$vendorDspPaths", true)
    Os.setenv("FORGE_SD_NATIVE_LIB_DIR", nativeLibDir, true)
    Log.i("ForgeAndFable", "ADSP_LIBRARY_PATH=${Os.getenv("ADSP_LIBRARY_PATH")}")

    // Force light system-bar icons against Forge & Fable's dark obsidian UI even when
    // the device OS theme is set to Light Mode.
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
    )
    super.onCreate(savedInstanceState)
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    webViewRef = webView

    ViewCompat.setOnApplyWindowInsetsListener(webView) { view, windowInsets ->
      val insets = windowInsets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
      )
      val density = view.resources.displayMetrics.density.coerceAtLeast(1f)
      val topCss = String.format(Locale.US, "%.2fpx", insets.top / density)
      val rightCss = String.format(Locale.US, "%.2fpx", insets.right / density)
      val bottomCss = String.format(Locale.US, "%.2fpx", insets.bottom / density)
      val leftCss = String.format(Locale.US, "%.2fpx", insets.left / density)

      val js = """
        (function(){
          var r = document.documentElement;
          if (r && r.style) {
            r.style.setProperty('--android-safe-top', '$topCss');
            r.style.setProperty('--android-safe-right', '$rightCss');
            r.style.setProperty('--android-safe-bottom', '$bottomCss');
            r.style.setProperty('--android-safe-left', '$leftCss');
          }
        })();
      """.trimIndent()
      latestInsetsJs = js
      webView.evaluateJavascript(js, null)

      // Return unconsumed so WebView's native env(safe-area-inset-*) and IME handling stay intact.
      windowInsets
    }

    ViewCompat.requestApplyInsets(webView)
    webView.postDelayed({ pushCachedInsetsToWebView() }, 250)
    webView.postDelayed({ pushCachedInsetsToWebView() }, 900)
  }

  override fun onWebViewHistoryChanged(webView: WebView) {
    super.onWebViewHistoryChanged(webView)
    pushCachedInsetsToWebView()
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (hasFocus) {
      webViewRef?.let { ViewCompat.requestApplyInsets(it) }
      pushCachedInsetsToWebView()
    }
  }

  override fun onDestroy() {
    webViewRef = null
    super.onDestroy()
  }

  private fun pushCachedInsetsToWebView() {
    val webView = webViewRef ?: return
    val js = latestInsetsJs ?: return
    webView.evaluateJavascript(js, null)
  }
}
