package com.floatscreen.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.floatscreen.app.DisplaySummary

@Composable
fun IpConnectDialog(
    currentIp: String,
    onDismiss: () -> Unit,
    onScan: () -> Unit,
    onConnectIp: (String) -> Unit
) {
    var ipText by remember(currentIp) { mutableStateOf(currentIp) }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = MaterialTheme.colorScheme.surface,
        title = { Text("PC Connection") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedTextField(
                    value = ipText,
                    onValueChange = { ipText = it },
                    label = { Text("IP Address") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                TextButton(onClick = {
                    onDismiss()
                    onScan()
                }) {
                    Text("Scan via mDNS")
                }
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    val clean = ipText.trim()
                    if (clean.isNotEmpty()) {
                        onConnectIp(clean)
                        onDismiss()
                    }
                }
            ) {
                Text("Connect")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Cancel")
            }
        }
    )
}

@Composable
fun AddDisplayDialog(
    defaultName: String,
    defaultWidth: Int,
    defaultHeight: Int,
    defaultFps: Int,
    onDismiss: () -> Unit,
    onAdd: (name: String, width: Int, height: Int, fps: Int) -> Unit
) {
    var name by remember { mutableStateOf(defaultName) }
    var width by remember { mutableStateOf(defaultWidth.toString()) }
    var height by remember { mutableStateOf(defaultHeight.toString()) }
    var fps by remember { mutableStateOf(defaultFps.toString()) }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = MaterialTheme.colorScheme.surface,
        title = { Text("Add Display") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("Name") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = width,
                        onValueChange = { width = it },
                        label = { Text("Width") },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        modifier = Modifier.weight(1f)
                    )
                    OutlinedTextField(
                        value = height,
                        onValueChange = { height = it },
                        label = { Text("Height") },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        modifier = Modifier.weight(1f)
                    )
                }
                OutlinedTextField(
                    value = fps,
                    onValueChange = { fps = it },
                    label = { Text("Frame Rate") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    modifier = Modifier.fillMaxWidth()
                )
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    val w = width.toIntOrNull() ?: defaultWidth
                    val h = height.toIntOrNull() ?: defaultHeight
                    val f = fps.toIntOrNull() ?: defaultFps
                    onAdd(name.trim().ifEmpty { defaultName }, w, h, f)
                    onDismiss()
                }
            ) {
                Text("Add")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Cancel")
            }
        }
    )
}

@Composable
fun UpdateDisplayDialog(
    display: DisplaySummary,
    onDismiss: () -> Unit,
    onUpdate: (name: String, width: Int, height: Int, fps: Int) -> Unit
) {
    var name by remember(display.name) { mutableStateOf(display.name) }
    var width by remember(display.width) { mutableStateOf(display.width.toString()) }
    var height by remember(display.height) { mutableStateOf(display.height.toString()) }
    var fps by remember(display.fps) { mutableStateOf(display.fps.toString()) }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = MaterialTheme.colorScheme.surface,
        title = { Text("Update Display") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("Name") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = width,
                        onValueChange = { width = it },
                        label = { Text("Width") },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        modifier = Modifier.weight(1f)
                    )
                    OutlinedTextField(
                        value = height,
                        onValueChange = { height = it },
                        label = { Text("Height") },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        modifier = Modifier.weight(1f)
                    )
                }
                OutlinedTextField(
                    value = fps,
                    onValueChange = { fps = it },
                    label = { Text("Frame Rate") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    modifier = Modifier.fillMaxWidth()
                )
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    val w = width.toIntOrNull() ?: display.width
                    val h = height.toIntOrNull() ?: display.height
                    val f = fps.toIntOrNull() ?: display.fps
                    onUpdate(name.trim().ifEmpty { display.name }, w, h, f)
                    onDismiss()
                }
            ) {
                Text("Save")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Cancel")
            }
        }
    )
}

@Composable
fun DeleteConfirmDialog(
    displayName: String,
    onDismiss: () -> Unit,
    onConfirmOk: () -> Unit
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = MaterialTheme.colorScheme.surface,
        title = { Text("Delete Display") },
        text = { Text("Delete \"$displayName\"?") },
        confirmButton = {
            Button(
                onClick = {
                    onConfirmOk()
                    onDismiss()
                }
            ) {
                Text("OK")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Cancel")
            }
        }
    )
}
