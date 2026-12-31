package com.forgeandfable.app

import android.os.Bundle
import android.system.Os
import android.util.Log
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    val nativeLibDir = applicationContext.applicationInfo.nativeLibraryDir
    val vendorDspPaths = "/odm/lib/rfsa/adsp;/vendor/lib/rfsa/adsp;/system/lib/rfsa/adsp;/system/vendor/lib/rfsa/adsp;/dsp"
    Os.setenv("ADSP_LIBRARY_PATH", "$nativeLibDir;$vendorDspPaths", true)
    Log.i("ForgeAndFable", "ADSP_LIBRARY_PATH=${Os.getenv("ADSP_LIBRARY_PATH")}")

    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }
}
