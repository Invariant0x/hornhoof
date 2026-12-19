import SwiftUI

struct PlacedObject: Identifiable {
    let id: String
    let x: Int
    let y: Int
}

/// Shows what the rule of the slice has placed; the rule itself lives in logic/place.ts.
struct PlaceView: View {
    let objects: [PlacedObject]

    var body: some View {
        List(objects) { object in Text("\(object.id): \(object.x), \(object.y)") }
    }
}
