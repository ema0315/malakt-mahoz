package app.malakt.mobile

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import android.util.Size as Pixels
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import java.util.concurrent.Executors

fun readCode(bytes: ByteArray, stride: Int, width: Int, height: Int): String? = try {
    val picture = PlanarYUVLuminanceSource(bytes, stride, height, 0, 0, width, height, false)
    QRCodeReader().decode(BinaryBitmap(HybridBinarizer(picture)), mapOf(DecodeHintType.TRY_HARDER to true)).text
} catch (_: ReaderException) { null }

private fun read(image: ImageProxy): String? {
    val plane = image.planes[0]
    val bytes = ByteArray(plane.rowStride * image.height)
    plane.buffer.rewind()
    plane.buffer.get(bytes, 0, minOf(bytes.size, plane.buffer.remaining()))
    return readCode(bytes, plane.rowStride, image.width, image.height)
}

@Composable
fun Scanner(modifier: Modifier, found: (String) -> Unit) {
    val context = LocalContext.current
    val granted = { ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED }
    var allowed by remember { mutableStateOf(granted()) }
    var fault by remember { mutableStateOf("") }
    val ask = rememberLauncherForActivityResult(RequestPermission()) { allowed = it }
    LaunchedEffect(Unit) { if (!allowed) ask.launch(Manifest.permission.CAMERA) }
    LifecycleResumeEffect(Unit) {
        allowed = granted()
        onPauseOrDispose {}
    }
    Box(modifier.clip(RoundedCornerShape(Round.lg)).background(Color(0xff1b1d22)).testTag("scanner"), Alignment.Center) {
        when {
            fault.isNotEmpty() -> Txt(fault, Modifier.padding(s(4)), color = Color.White)
            allowed -> {
                Camera(found) { fault = it }
                Box(Modifier.fillMaxSize(.62f).border(3.dp, Color.White, RoundedCornerShape(s(5))))
            }
            else -> Btn(tr("カメラを許可"), "camera", tag = "camera-allow") {
                if ((context as? Activity)?.shouldShowRequestPermissionRationale(Manifest.permission.CAMERA) == true) ask.launch(Manifest.permission.CAMERA)
                else context.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)))
            }
        }
    }
}

@Composable
private fun Camera(found: (String) -> Unit, failed: (String) -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val heard by rememberUpdatedState(found)
    val view = remember {
        PreviewView(context).apply {
            implementationMode = PreviewView.ImplementationMode.COMPATIBLE
            scaleType = PreviewView.ScaleType.FILL_CENTER
        }
    }
    DisposableEffect(owner) {
        val main = ContextCompat.getMainExecutor(context)
        val pool = Executors.newSingleThreadExecutor()
        val waiting = ProcessCameraProvider.getInstance(context)
        var used: ProcessCameraProvider? = null
        var gone = false
        waiting.addListener({
            if (!gone) try {
                val cameras = waiting.get()
                val picture = Preview.Builder().build().apply { surfaceProvider = view.surfaceProvider }
                val size = ResolutionSelector.Builder().setResolutionStrategy(ResolutionStrategy(Pixels(1280, 720), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)).build()
                val reader = ImageAnalysis.Builder().setResolutionSelector(size).setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST).build()
                reader.setAnalyzer(pool) { image ->
                    val code = image.use(::read)
                    if (code?.startsWith(LINK_CODE) == true) main.execute { if (!gone) heard(code) }
                }
                cameras.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, picture, reader)
                used = cameras
            } catch (_: Exception) { failed(tr("カメラを使えません")) }
        }, main)
        onDispose {
            gone = true
            used?.unbindAll()
            pool.shutdown()
        }
    }
    AndroidView({ view }, Modifier.fillMaxSize())
}
