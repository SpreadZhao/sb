package me.spreadzhao.sb

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.*
import net.engawapg.lib.zoomable.rememberZoomState
import net.engawapg.lib.zoomable.zoomable

internal sealed interface Picture {
    data object Loading : Picture
    data class Ready(val path: String, val bitmap: ImageBitmap) : Picture
    data class Label(val text: String) : Picture
}

@Composable
internal fun picture(repo: Repository, path: String, width: Int, thumbnail: Picture.Ready? = null): Picture {
    val revision by repo.annex.revision.collectAsState()
    return key(repo, path, width, revision) {
        produceState<Picture>(thumbnail ?: Picture.Loading) {
            value = try {
                withContext(Dispatchers.IO) { Picture.Ready(path, repo.image(path, width).asImageBitmap()) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                thumbnail ?: Picture.Label(e.message ?: "Image unavailable")
            }
        }.value
    }
}

@Composable
internal fun ImagePreview(repo: Repository, path: String, thumbnail: Picture.Ready? = null, dismiss: () -> Unit) {
    Dialog(
        onDismissRequest = dismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        Box(Modifier.fillMaxSize().background(Color.Black), contentAlignment = Alignment.Center) {
            when (val image = picture(repo, path, 3200, thumbnail)) {
                Picture.Loading -> CircularProgressIndicator(color = Color.White)
                is Picture.Label -> Text(image.text, Modifier.padding(24.dp), color = Color.White)
                is Picture.Ready -> PreviewImage(image)
            }
            FilledIconButton(
                onClick = dismiss,
                modifier = Modifier.align(Alignment.TopEnd).safeDrawingPadding().padding(12.dp),
                colors = IconButtonDefaults.filledIconButtonColors(containerColor = Color.Black.copy(alpha = .6f)),
            ) {
                Icon(Icons.Rounded.Close, "Close preview", tint = Color.White)
            }
        }
    }
}

@Composable
internal fun PreviewImage(image: Picture.Ready) {
    val bitmap = image.bitmap
    val zoom = rememberZoomState(
        maxScale = 5f,
        contentSize = Size(bitmap.width.toFloat(), bitmap.height.toFloat()),
    )
    Image(
        bitmap, image.path.substringAfterLast('/'),
        Modifier.fillMaxSize().zoomable(zoom),
        contentScale = ContentScale.Fit,
    )
}
