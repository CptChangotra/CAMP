// Draw the robots used in notifications: swift scripts/make-robots.swift
// Run from the repository root on a Mac.
import AppKit
import CoreText

let fonts = URL(fileURLWithPath: "crates/camp-app/ui/fonts/JetBrainsMonoNerdFont-SemiBold.ttf")
let provider = CGDataProvider(url: fonts as CFURL)!
let font = CTFontCreateWithGraphicsFont(CGFont(provider)!, 78, nil, nil) as NSFont

for (name, color) in [
  ("alert", NSColor(srgbRed: 0.96, green: 0.69, blue: 0.30, alpha: 1)),
  ("excited", NSColor(srgbRed: 0.40, green: 0.81, blue: 0.59, alpha: 1)),
  ("sad", NSColor(srgbRed: 1.0, green: 0.271, blue: 0.227, alpha: 1)),
] {
  let art = try! String(contentsOfFile: "assets/robots/\(name).txt", encoding: .utf8)
  let lines = art.split(separator: "\n")
  let side = 512
  let image = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8,
    samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
    bytesPerRow: 0, bitsPerPixel: 0)!
  NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: image)
  NSColor(srgbRed: 0.114, green: 0.114, blue: 0.125, alpha: 1).setFill()
  NSBezierPath(roundedRect: NSRect(x: 0, y: 0, width: side, height: side), xRadius: 96, yRadius: 96)
    .fill()
  let style: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color, .ligature: 0]
  let cell = ("x" as NSString).size(withAttributes: style).width
  // Columns 1 to 9 hold the head; centre on its middle, column 5.
  let left = Double(side) / 2 - cell * 5.5
  let step = 88.0
  for (i, line) in lines.enumerated() {
    let y = Double(side) / 2 + step * (1.55 - Double(i)) - 28
    for (column, character) in line.enumerated() {
      let at = NSPoint(x: left + cell * Double(column), y: y - 24)
      (String(character) as NSString).draw(at: at, withAttributes: style)
    }
  }
  let png = image.representation(using: .png, properties: [:])!
  try! png.write(to: URL(fileURLWithPath: "assets/robots/\(name).png"))
}
