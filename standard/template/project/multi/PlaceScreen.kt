package app.field

import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable

/** Shows what the rule of the slice has placed; the rule itself lives in logic/place.ts. */
@Composable
fun PlaceScreen(objects: List<Triple<String, Int, Int>>) {
    LazyColumn { items(objects) { (id, x, y) -> Text("$id: $x, $y") } }
}
