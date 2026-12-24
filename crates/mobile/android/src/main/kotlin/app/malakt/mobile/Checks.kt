package app.malakt.mobile

object Checks {
    private val running = mutableSetOf<String>()

    fun begin(target: String) = running.add(target)

    fun finish(target: String) {
        running.remove(target)
    }
}
