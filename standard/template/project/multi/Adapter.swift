/// The adapter of the engine for iOS: the geometry of core/geometry.ts, one function.
func insideField(_ bounds: Int, x: Int, y: Int) -> Bool {
    x >= 0 && y >= 0 && x < bounds && y < bounds
}
