package app.field

/** The adapter of the engine for Android: the geometry of core/geometry.ts, one function. */
fun insideField(bounds: Int, x: Int, y: Int): Boolean = x in 0 until bounds && y in 0 until bounds
