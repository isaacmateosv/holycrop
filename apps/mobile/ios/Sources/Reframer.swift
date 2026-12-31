import CoreImage
import CoreVideo
import Metal

/// Crops and scales pictures on the GPU.
final class Reframer {
    private let context: CIContext
    private var pools: [String: CVPixelBufferPool] = [:]

    init() {
        // Pictures pass through in their own colour space; converting would only cost time.
        let options: [CIContextOption: Any] = [
            .workingColorSpace: NSNull(), .cacheIntermediates: false,
        ]
        context = MTLCreateSystemDefaultDevice().map { CIContext(mtlDevice: $0, options: options) }
            ?? CIContext(options: options)
    }

    /// `crop` is normalized with a top-left origin; the result is a BGRA picture.
    func render(_ source: CVPixelBuffer, crop: CGRect, to size: CGSize) -> CVPixelBuffer? {
        guard let output = makeBuffer(size) else { return nil }
        let (w, h) = (
            CGFloat(CVPixelBufferGetWidth(source)), CGFloat(CVPixelBufferGetHeight(source))
        )
        // Core Image counts from the bottom left.
        let rect = CGRect(
            x: crop.minX * w, y: (1 - crop.maxY) * h, width: crop.width * w, height: crop.height * h)
        guard rect.width > 0, rect.height > 0 else { return nil }
        let image = CIImage(cvPixelBuffer: source)
            .clampedToExtent()
            .transformed(by: CGAffineTransform(translationX: -rect.minX, y: -rect.minY))
            .transformed(
                by: CGAffineTransform(
                    scaleX: size.width / rect.width, y: size.height / rect.height),
                highQualityDownsample: true)
        let bounds = CGRect(origin: .zero, size: size)
        context.render(image.cropped(to: bounds), to: output, bounds: bounds, colorSpace: nil)
        CVBufferPropagateAttachments(source, output)
        // The matrix describes YCbCr pictures; this one is RGB.
        CVBufferRemoveAttachment(output, kCVImageBufferYCbCrMatrixKey)
        return output
    }

    private func makeBuffer(_ size: CGSize) -> CVPixelBuffer? {
        let key = "\(Int(size.width))x\(Int(size.height))"
        if pools[key] == nil {
            let attributes: [CFString: Any] = [
                kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_32BGRA,
                kCVPixelBufferWidthKey: Int(size.width),
                kCVPixelBufferHeightKey: Int(size.height),
                kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary,
                kCVPixelBufferMetalCompatibilityKey: true,
            ]
            var pool: CVPixelBufferPool?
            CVPixelBufferPoolCreate(nil, nil, attributes as CFDictionary, &pool)
            pools[key] = pool
        }
        guard let pool = pools[key] else { return nil }
        var buffer: CVPixelBuffer?
        CVPixelBufferPoolCreatePixelBuffer(nil, pool, &buffer)
        return buffer
    }
}
