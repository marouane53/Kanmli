// Draws the menu-bar icon (a template image: black on transparent, macOS tints it).
// Usage: swift scripts/make-icon.swift app/Resources/MenuIcon.tiff
import AppKit

func render(_ px: CGFloat) -> NSBitmapImageRep {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(px * 22 / 16), pixelsHigh: Int(px),
                               bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                               colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    rep.size = NSSize(width: 22, height: 16)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    let box = NSBezierPath(roundedRect: NSRect(x: 0.75, y: 0.75, width: 20.5, height: 14.5), xRadius: 3.5, yRadius: 3.5)
    NSColor.black.setStroke()
    box.lineWidth = 1.5
    box.stroke()
    let ar = NSAttributedString(string: "ع", attributes: [.font: NSFont.boldSystemFont(ofSize: 11), .foregroundColor: NSColor.black])
    let la = NSAttributedString(string: "a", attributes: [.font: NSFont.systemFont(ofSize: 9.5, weight: .semibold), .foregroundColor: NSColor.black])
    ar.draw(at: NSPoint(x: 11.2, y: 2.6))
    la.draw(at: NSPoint(x: 3.8, y: 2.0))
    NSGraphicsContext.restoreGraphicsState()
    return rep
}

let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "MenuIcon.tiff"
guard out.hasSuffix(".tiff") else {
    fputs("error: output path must end in .tiff (got \(out))\n", stderr)
    exit(1)
}
let image = NSImage(size: NSSize(width: 22, height: 16))
image.addRepresentation(render(16))
image.addRepresentation(render(32))
try! image.tiffRepresentation!.write(to: URL(fileURLWithPath: out))
// A large preview to check the drawing.
let big = render(128)
let preview = String(out.dropLast(5)) + "-preview.png"
try! big.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: preview))
print("wrote \(out)")
