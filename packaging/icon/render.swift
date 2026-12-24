// Draws an SVG file with WebKit, because AppKit ignores SVG filters.
//
//   swift render.swift in.svg pixels out.png [pixels out.png ...]
import WebKit

let arguments = Array(CommandLine.arguments.dropFirst())
let svg = try Data(contentsOf: URL(fileURLWithPath: arguments[0])).base64EncodedString()
let view = WKWebView(frame: .zero)
let script = """
    const image = new Image();
    image.src = "data:image/svg+xml;base64," + svg;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = size;
    canvas.getContext("2d").drawImage(image, 0, 0, size, size);
    return canvas.toDataURL("image/png").split(",")[1];
    """

Task { @MainActor in
    do {
        for i in stride(from: 1, to: arguments.count - 1, by: 2) {
            let png = try await view.callAsyncJavaScript(
                script, arguments: ["svg": svg, "size": Int(arguments[i])!], contentWorld: .page)
            try Data(base64Encoded: png as! String)!.write(to: URL(fileURLWithPath: arguments[i + 1]))
        }
        exit(0)
    } catch {
        print(error)
        exit(1)
    }
}
RunLoop.main.run()
