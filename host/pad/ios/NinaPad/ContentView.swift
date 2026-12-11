import SwiftUI
import UniformTypeIdentifiers

/// `.loro` file for `.fileExporter`/`fileImporter`.
struct LoroFile: FileDocument {
    static var readableContentTypes: [UTType] { [loroType] }
    var data: Data

    init(data: Data = Data()) { self.data = data }

    init(configuration: ReadConfiguration) throws {
        data = configuration.file.regularFileContents ?? Data()
    }

    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: data)
    }
}

struct ContentView: View {
    @StateObject private var store = DocStore()
    /// Incremented whenever `store.pad` is replaced — the canvas uses it to
    /// know the engine must re-attach to the CAMetalLayer.
    @State private var generation = 0
    @State private var opening = false
    @State private var merging = false
    @State private var exporting = false

    var body: some View {
        ZStack(alignment: .top) {
            PadCanvasRepresentable(store: store, generation: generation)
                .ignoresSafeArea()

            HStack(spacing: 14) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(store.title).font(.headline)
                    Text(store.status).font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                Picker("pen", selection: $store.pen) {
                    Text("comment").tag("comment")
                    Text("code").tag("code")
                }
                .pickerStyle(.segmented)
                .frame(width: 170)
                Toggle("finger", isOn: $store.fingerDraws)
                    .toggleStyle(.button)
                Button("Open") { opening = true }
                Button("Merge") { merging = true }
                Button("Export") { exporting = true }
            }
            .padding(10)
            .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 12))
            .padding(10)
        }
        .fileImporter(isPresented: $opening, allowedContentTypes: [loroType]) { r in
            if case let .success(url) = r, let data = read(url) {
                store.replace(with: data)
                generation += 1
            }
        }
        .fileImporter(isPresented: $merging, allowedContentTypes: [loroType]) { r in
            if case let .success(url) = r, let data = read(url) {
                store.merge(with: data)
                generation += 1
            }
        }
        .fileExporter(
            isPresented: $exporting,
            document: LoroFile(data: store.exportData() ?? Data()),
            contentType: loroType,
            defaultFilename: store.title.isEmpty ? "page" : store.title
        ) { _ in }
        .alert("NinaPad", isPresented: .init(
            get: { store.error != nil },
            set: { if !$0 { store.error = nil } }
        )) {
            Button("OK", role: .cancel) { store.error = nil }
        } message: {
            Text(store.error ?? "")
        }
    }

    /// Security-scoped read for picker URLs.
    private func read(_ url: URL) -> Data? {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        return try? Data(contentsOf: url)
    }
}
