package me.spreadzhao.sb

import android.util.Patterns
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.json.JSONArray
import org.json.JSONObject

@Composable
internal fun PropertyRow(property: Property, hit: List<Any>?, size: Int, follow: (String) -> Unit) {
    val style = MaterialTheme.typography.bodyMedium.copy(fontSize = (size - 2).sp, lineHeight = (size + 4).sp)
    ProvideTextStyle(style) {
        if (property.name == null) {
            var open by rememberSaveable { mutableStateOf(hit != null) }
            Disclosure("YAML source", open) { open = !open }
            if (open) Text(property.value.toString())
        } else {
            Field(property.name, property.value, listOf(property.name), hit, follow)
        }
    }
}

@Composable
private fun Field(name: String, value: Any, path: List<Any>, hit: List<Any>?, follow: (String) -> Unit) {
    val colors = MaterialTheme.colorScheme
    val background = if (hit == path) Modifier.background(colors.primaryContainer, MaterialTheme.shapes.small)
        else Modifier
    Row(Modifier.fillMaxWidth().then(background).padding(vertical = 4.dp, horizontal = 3.dp)) {
        Text(name, Modifier.weight(.29f), color = colors.onSurfaceVariant)
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(.71f)) {
            Value(value, name == "tags", path, hit, follow)
        }
    }
}

@Composable
private fun Value(value: Any, tags: Boolean, path: List<Any>, hit: List<Any>?, follow: (String) -> Unit) {
    val colors = MaterialTheme.colorScheme
    var open by rememberSaveable(path) { mutableStateOf(hit?.take(path.size) == path) }
    when {
        value is JSONObject && value.length() > 0 -> {
            Disclosure(if (value.length() == 1) "1 field" else "${value.length()} fields", open) { open = !open }
            if (open) {
                for (key in value.keys()) {
                    Field(key, value.get(key), path + key, hit, follow)
                }
            }
        }
        value is JSONArray && value.length() > 0 -> {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Top) {
                FlowRow(
                    modifier = Modifier.weight(1f),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                    maxLines = if (open) Int.MAX_VALUE else 1,
                ) {
                    repeat(value.length()) { index ->
                        val itemPath = path + index
                        val selected = hit == itemPath
                        val mark = if (selected) Modifier.background(colors.primaryContainer, MaterialTheme.shapes.small)
                            .padding(horizontal = 3.dp) else Modifier
                        Column(mark) { Value(value.get(index), tags && !selected, itemPath, hit, follow) }
                    }
                }
                if (value.length() > 1) {
                    Icon(if (open) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                        if (open) "Collapse list" else "Expand list",
                        Modifier.clickable { open = !open }.padding(horizontal = 4.dp).size(24.dp))
                }
            }
        }
        else -> {
            val text = value.toString().ifEmpty { "\"\"" }
            val linkStyle = TextLinkStyles(SpanStyle(color = colors.primary, textDecoration = TextDecoration.Underline))
            val label = remember(text, colors, follow) {
                buildAnnotatedString {
                    append(text)
                    val matcher = Patterns.WEB_URL.matcher(text)
                    while (matcher.find()) {
                        val url = matcher.group()
                        if (url.startsWith("http://") || url.startsWith("https://")) {
                            addLink(LinkAnnotation.Clickable(url, linkStyle) { follow(url) }, matcher.start(), matcher.end())
                        }
                    }
                }
            }
            if (tags && value is String) {
                Surface(shape = CircleShape, color = colors.secondaryContainer) {
                    Text(label, Modifier.padding(horizontal = 9.dp, vertical = 2.dp))
                }
            } else Text(label)
        }
    }
}

@Composable
private fun Disclosure(label: String, open: Boolean, toggle: () -> Unit) {
    Row(Modifier.clickable(onClick = toggle).padding(vertical = 3.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(if (open) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
            if (open) "Collapse" else "Expand", Modifier.size(22.dp))
        Text(label, color = MaterialTheme.colorScheme.primary)
    }
}
