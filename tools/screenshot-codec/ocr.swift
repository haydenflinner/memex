// Vision OCR over many images: one JSON line per image.
//   swiftc -O ocr.swift -o .build/ocr && .build/ocr [--fast] a.png b.webp ...   (or paths on stdin)
// Line: {"path", "w", "h", "ms", "lines": [{"t": text, "c": confidence, "b": [x, y, w, h]}]}
// Boxes are in image pixels, origin top-left. Reads any format ImageIO decodes
// (PNG, JPEG, HEIC, WebP, AVIF); JPEG XL needs a PNG decode first.
import CoreGraphics
import Foundation
import ImageIO
import Vision

var fast = false
var paths: [String] = []
for a in CommandLine.arguments.dropFirst() { if a == "--fast" { fast = true } else { paths.append(a) } }
if paths.isEmpty { while let l = readLine() { if !l.isEmpty { paths.append(l) } } }  // no args: one path per stdin line
for p in paths {
  autoreleasepool {
    var row: [String: Any] = ["path": p]
    guard let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: p) as CFURL, nil),
          let img = CGImageSourceCreateImageAtIndex(src, 0, nil) else {
      row["error"] = "decode"; print(String(data: try! JSONSerialization.data(withJSONObject: row), encoding: .utf8)!); return
    }
    let W = Double(img.width), H = Double(img.height)
    row["w"] = img.width; row["h"] = img.height
    let req = VNRecognizeTextRequest()
    req.recognitionLevel = fast ? .fast : .accurate
    req.usesLanguageCorrection = !fast
    let t0 = CFAbsoluteTimeGetCurrent()
    try? VNImageRequestHandler(cgImage: img).perform([req])
    row["ms"] = Int((CFAbsoluteTimeGetCurrent() - t0) * 1000)
    row["lines"] = (req.results ?? []).compactMap { o -> [String: Any]? in
      guard let c = o.topCandidates(1).first else { return nil }
      let b = o.boundingBox  // normalized, origin bottom-left
      return ["t": c.string, "c": (Double(c.confidence) * 100).rounded() / 100,
              "b": [Int(b.minX * W), Int((1 - b.maxY) * H), Int(b.width * W), Int(b.height * H)]]
    }
    print(String(data: try! JSONSerialization.data(withJSONObject: row, options: [.sortedKeys]), encoding: .utf8)!)
    fflush(stdout)
  }
}
