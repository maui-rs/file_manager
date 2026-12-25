import Foundation

typealias Completion = @convention(c) (UInt64, UnsafePointer<CChar>?, UnsafePointer<CChar>?) -> Void
enum Failure: LocalizedError {
  case message(String)
  var errorDescription: String? {
    switch self {
    case .message(let value): return value
    }
  }
}

@_cdecl("maui_file_manager_invoke")
func invoke(_ id: UInt64, _ input: UnsafePointer<CChar>, _ finish: @escaping Completion) {
  let data = Data(String(cString: input).utf8)
  let reply: (Any?, Error?) -> Void = { result, error in
    do {
      if let error = error { throw error }
      let encoded = try JSONSerialization.data(
        withJSONObject: result ?? NSNull(), options: [.fragmentsAllowed])
      String(decoding: encoded, as: UTF8.self).withCString { finish(id, $0, nil) }
    } catch {
      error.localizedDescription.withCString { finish(id, nil, $0) }
    }
  }
  do {
    guard let args = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
      throw Failure.message("Invalid plugin arguments")
    }
    try handle(args, reply)
  } catch { reply(nil, error) }
}

#if os(macOS) || os(iOS)
  import UniformTypeIdentifiers
  import Photos

  private typealias Reply = (Any?, Error?) -> Void
  private var scopes: [String: [URL]] = [:]
  private var temporary: [String: URL] = [:]
  private func entry(_ url: URL, _ persistent: Bool) throws -> [String: Any] {
    let path = url.path
    let scoped = url.startAccessingSecurityScopedResource()
    do {
      let meta = try? url.resourceValues(forKeys: [
        .isDirectoryKey, .fileSizeKey, .contentModificationDateKey, .contentTypeKey,
      ])
      var item: [String: Any] = [
        "path": path, "name": url.lastPathComponent,
        "directory": meta?.isDirectory ?? url.hasDirectoryPath,
      ]
      item["size"] = meta?.fileSize
      item["modified"] = meta?.contentModificationDate.map {
        Int64($0.timeIntervalSince1970 * 1000)
      }
      item["mime"] = meta?.contentType?.preferredMIMEType
      if persistent {
        #if os(macOS)
          let options: URL.BookmarkCreationOptions = [.withSecurityScope]
        #else
          let options: URL.BookmarkCreationOptions = [.minimalBookmark]
        #endif
        item["bookmark"] = try url.bookmarkData(
          options: options, includingResourceValuesForKeys: nil, relativeTo: nil
        ).base64EncodedString()
      }
      if scoped { scopes[path, default: []].append(url) }
      return item
    } catch {
      if scoped { url.stopAccessingSecurityScopedResource() }
      throw error
    }
  }
  private func release(_ path: String) {
    scopes[path]?.popLast()?.stopAccessingSecurityScopedResource()
    if scopes[path]?.isEmpty == true { scopes.removeValue(forKey: path) }
    if let dir = temporary.removeValue(forKey: path) {
      try? FileManager.default.removeItem(at: dir)
    }
  }
  private func finish(_ urls: [URL], _ persistent: Bool, _ done: Reply) {
    var items: [[String: Any]] = []
    do {
      for url in urls { items.append(try entry(url, persistent)) }
      done(items, nil)
    } catch {
      for item in items { if let path = item["path"] as? String { release(path) } }
      done(nil, error)
    }
  }
  private func exportPhoto(_ identifier: String, _ done: @escaping Reply) throws {
    guard
      let asset = PHAsset.fetchAssets(withLocalIdentifiers: [identifier], options: nil).firstObject,
      let source = PHAssetResource.assetResources(for: asset).first
    else { throw Failure.message("Photo is missing or access was denied") }
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(
      UUID().uuidString, isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let url = dir.appendingPathComponent((source.originalFilename as NSString).lastPathComponent)
    let options = PHAssetResourceRequestOptions()
    options.isNetworkAccessAllowed = true
    PHAssetResourceManager.default().writeData(for: source, toFile: url, options: options) {
      error in
      DispatchQueue.main.async {
        do {
          if let error = error { throw error }
          let result = try entry(url, false)
          temporary[url.path] = dir
          done(result, nil)
        } catch {
          try? FileManager.default.removeItem(at: dir)
          done(nil, error)
        }
      }
    }
  }
  #if os(iOS)
    import UIKit
    private final class PickerDelegate: NSObject, UIDocumentPickerDelegate,
      UIAdaptivePresentationControllerDelegate
    {
      static var active: PickerDelegate?
      let done: Reply
      let persistent: Bool
      let temp: URL?
      init(done: @escaping Reply, persistent: Bool, temp: URL?) {
        self.done = done
        self.persistent = persistent
        self.temp = temp
      }
      func complete(_ urls: [URL]) {
        guard Self.active === self else { return }
        Self.active = nil
        if let dir = temp { try? FileManager.default.removeItem(at: dir) }
        finish(urls, persistent, done)
      }
      func documentPicker(
        _ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]
      ) { complete(urls) }
      func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) { complete([]) }
      func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
        complete([])
      }
    }
  #else
    import AppKit
  #endif
  private func pick(_ r: [String: Any], _ op: String, _ done: @escaping Reply) throws {
    let persistent = r["persistent"] as? Bool ?? false
    let multiple = r["multiple"] as? Bool ?? false
    let groups = r["types"] as? [[String: Any]] ?? []
    var types: [UTType] = []
    for group in groups {
      for ext in group["extensions"] as? [String] ?? [] {
        if let type = UTType(filenameExtension: ext) { types.append(type) }
      }
      for mime in group["mimeTypes"] as? [String] ?? [] {
        if let type = UTType(mimeType: mime) { types.append(type) }
      }
      for uti in group["identifiers"] as? [String] ?? [] {
        if let type = UTType(uti) { types.append(type) }
      }
    }
    let initial = (r["initialDirectory"] as? String).map {
      URL(fileURLWithPath: $0, isDirectory: true)
    }
    #if os(macOS)
      let panel: NSSavePanel
      if op == "save" {
        panel = NSSavePanel()
        panel.nameFieldStringValue = r["suggestedName"] as? String ?? "Untitled"
      } else {
        let open = NSOpenPanel()
        open.canChooseDirectories = op == "directory"
        open.canChooseFiles = op == "open"
        open.allowsMultipleSelection = multiple
        panel = open
      }
      panel.canCreateDirectories = true
      if !types.isEmpty && op != "directory" { panel.allowedContentTypes = types }
      panel.showsHiddenFiles = r["showHidden"] as? Bool ?? false
      if let title = r["title"] as? String { panel.title = title }
      if let label = r["confirmLabel"] as? String { panel.prompt = label }
      panel.directoryURL = initial
      panel.begin { response in
        let urls = (panel as? NSOpenPanel)?.urls ?? [panel.url].compactMap { $0 }
        finish(response == .OK ? urls : [], persistent, done)
      }
    #else
      guard PickerDelegate.active == nil,
        var presenter = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene })
          .first(where: { $0.activationState == .foregroundActive })?.windows.first(where: {
            $0.isKeyWindow
          })?.rootViewController
      else { throw Failure.message("No presenter available") }
      while let next = presenter.presentedViewController { presenter = next }
      var temp: URL?
      let picker: UIDocumentPickerViewController
      if op == "save" {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(
          UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let file = dir.appendingPathComponent(r["suggestedName"] as? String ?? "Untitled")
        try Data().write(to: file)
        temp = dir
        picker = UIDocumentPickerViewController(forExporting: [file], asCopy: false)
      } else {
        picker = UIDocumentPickerViewController(
          forOpeningContentTypes: op == "directory" ? [.folder] : types.isEmpty ? [.item] : types,
          asCopy: false)
        picker.allowsMultipleSelection = multiple
      }
      let delegate = PickerDelegate(done: done, persistent: persistent, temp: temp)
      PickerDelegate.active = delegate
      picker.delegate = delegate
      picker.directoryURL = initial
      picker.presentationController?.delegate = delegate
      presenter.present(picker, animated: true)
    #endif
  }
#endif

private func handle(_ r: [String: Any], _ done: @escaping (Any?, Error?) -> Void) throws {
  DispatchQueue.main.async {
    do {
      let op = r["op"] as? String ?? ""
      #if os(macOS) || os(iOS)
        let path = r["path"] as? String ?? ""
        switch op {
        case "restore":
          guard let encoded = r["bookmark"] as? String, let data = Data(base64Encoded: encoded)
          else { throw Failure.message("Invalid bookmark") }
          var stale = false
          #if os(macOS)
            let options: URL.BookmarkResolutionOptions = [.withSecurityScope, .withoutUI]
          #else
            let options: URL.BookmarkResolutionOptions = []
          #endif
          let url = try URL(
            resolvingBookmarkData: data, options: options, relativeTo: nil,
            bookmarkDataIsStale: &stale)
          done(try entry(url, true), nil)
        #if os(iOS)
          case "sharedDocuments":
            guard Bundle.main.object(forInfoDictionaryKey: "UIFileSharingEnabled") as? Bool == true,
              Bundle.main.object(forInfoDictionaryKey: "LSSupportsOpeningDocumentsInPlace") as? Bool
                == true
            else {
              done(nil, nil)
              return
            }
            let directory = try FileManager.default.url(
              for: .documentDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            done(try entry(directory, false), nil)
        #endif
        case "photo": try exportPhoto(r["asset"] as? String ?? "", done)
        case "release":
          release(path)
          done(nil, nil)
        case "open", "directory", "save": try pick(r, op, done)
        #if os(macOS)
          case "reveal":
            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
            done(nil, nil)
        #endif
        default: throw Failure.message("File operation unavailable")
        }
      #else
        if op == "release" {
          done(nil, nil)
        } else {
          throw Failure.message("This platform only supports sandbox files")
        }
      #endif
    } catch { done(nil, error) }
  }
}
