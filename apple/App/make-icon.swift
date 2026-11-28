// SPDX-License-Identifier: AGPL-3.0-or-later

// Draws the app icon, the site's favicon design, into an .iconset:
//   swift apple/App/make-icon.swift OUT.iconset && iconutil -c icns OUT.iconset

import AppKit

let out = URL(fileURLWithPath: CommandLine.arguments[1])
try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
for points in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let size = points * scale
        let image = NSImage(size: NSSize(width: size, height: size), flipped: false) { rect in
            // macOS icons leave a margin around the shape.
            let unit = rect.width / 16
            let tile = rect.insetBy(dx: unit * 1.25, dy: unit * 1.25)
            NSColor(red: 0x1f / 255, green: 0x1b / 255, blue: 0x16 / 255, alpha: 1).setFill()
            NSBezierPath(roundedRect: tile, xRadius: tile.width * 0.225, yRadius: tile.width * 0.225).fill()
            NSColor(red: 0xf0 / 255, green: 0x8a / 255, blue: 0x4b / 255, alpha: 1).setFill()
            let s = tile.width / 16
            NSRect(x: tile.minX + 4 * s, y: tile.minY + 3 * s, width: 8 * s, height: 2 * s).fill()
            return true
        }
        let rep = NSBitmapImageRep(data: image.tiffRepresentation!)!
        let name = scale == 1 ? "icon_\(points)x\(points).png" : "icon_\(points)x\(points)@2x.png"
        try rep.representation(using: .png, properties: [:])!.write(to: out.appendingPathComponent(name))
    }
}
