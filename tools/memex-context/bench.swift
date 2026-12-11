// memex-context bench: per-frame cost of the steps after capture.
// Input: full-screen PNGs (stand-ins for a ScreenCaptureKit frame).
// Steps: decode, downscale to 1280 px wide, JPEG/HEIC encode, Vision OCR.
// Build: swiftc -O bench.swift -o .build/bench
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers
import Vision

func now() -> Double { CFAbsoluteTimeGetCurrent() }
func cpu() -> Double {
  var r = rusage(); getrusage(RUSAGE_SELF, &r)
  return Double(r.ru_utime.tv_sec + r.ru_stime.tv_sec) + Double(r.ru_utime.tv_usec + r.ru_stime.tv_usec) / 1e6
}
func r2(_ x: Double) -> Double { (x * 100).rounded() / 100 }

func load(_ path: String) -> CGImage {
  let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil)!
  return CGImageSourceCreateImageAtIndex(src, 0, [kCGImageSourceShouldCacheImmediately: true] as CFDictionary)!
}
func scale(_ img: CGImage, width: Int) -> CGImage {
  let h = img.height * width / img.width
  let ctx = CGContext(data: nil, width: width, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
  ctx.interpolationQuality = .medium
  ctx.draw(img, in: CGRect(x: 0, y: 0, width: width, height: h))
  return ctx.makeImage()!
}
func encode(_ img: CGImage, _ type: UTType, _ q: Double) -> Data {
  let d = NSMutableData()
  let dst = CGImageDestinationCreateWithData(d, type.identifier as CFString, 1, nil)!
  CGImageDestinationAddImage(dst, img, [kCGImageDestinationLossyCompressionQuality: q] as CFDictionary)
  CGImageDestinationFinalize(dst)
  return d as Data
}
func ocr(_ img: CGImage, _ level: VNRequestTextRecognitionLevel) -> (Int, Int) {
  let req = VNRecognizeTextRequest()
  req.recognitionLevel = level
  req.usesLanguageCorrection = level == .accurate
  try! VNImageRequestHandler(cgImage: img).perform([req])
  let lines = (req.results ?? []).compactMap { $0.topCandidates(1).first?.string }
  return (lines.count, lines.joined(separator: "\n").count)
}

// Each step: wall ms and CPU ms (CPU can exceed wall: Vision is multithreaded / uses the ANE).
func step(_ name: String, _ row: inout [String: Any], _ f: () -> Any) -> Any {
  let w0 = now(), c0 = cpu()
  let v = f()
  row[name + "_ms"] = r2((now() - w0) * 1000)
  row[name + "_cpu_ms"] = r2((cpu() - c0) * 1000)
  return v
}

let warm = load(CommandLine.arguments[1])
_ = ocr(scale(warm, width: 1280), .fast)  // warm Vision's models once
for path in CommandLine.arguments.dropFirst() {
  var row: [String: Any] = ["frame": (path as NSString).lastPathComponent]
  let img = step("decode_png", &row) { load(path) } as! CGImage
  row["px"] = "\(img.width)x\(img.height)"
  let raw = img.width * img.height * 4
  row["raw_bytes"] = raw
  let png = step("encode_png_full", &row) { encode(img, .png, 1) } as! Data
  row["png_full_bytes"] = png.count
  let small = step("downscale_1280", &row) { scale(img, width: 1280) } as! CGImage
  let jpg = step("encode_jpeg_1280_q60", &row) { encode(small, .jpeg, 0.6) } as! Data
  row["jpeg_1280_bytes"] = jpg.count
  let heic = step("encode_heic_1280_q50", &row) { encode(small, .heic, 0.5) } as! Data
  row["heic_1280_bytes"] = heic.count
  let (fl, fc) = step("ocr_fast_1280", &row) { ocr(small, .fast) } as! (Int, Int)
  row["ocr_fast_1280_lines"] = fl; row["ocr_fast_1280_chars"] = fc
  let (al, ac) = step("ocr_accurate_full", &row) { ocr(img, .accurate) } as! (Int, Int)
  row["ocr_accurate_full_lines"] = al; row["ocr_accurate_full_chars"] = ac
  let data = try! JSONSerialization.data(withJSONObject: row, options: [.sortedKeys])
  print(String(data: data, encoding: .utf8)!)
}
