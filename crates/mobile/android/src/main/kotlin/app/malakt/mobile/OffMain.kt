package app.malakt.mobile

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

suspend fun <T> offMain(block: suspend CoroutineScope.() -> T): T =
    withContext(Dispatchers.Main.immediate) { withContext(Dispatchers.IO, block) }
