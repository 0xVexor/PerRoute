import AppKit
import Darwin
import Foundation
import WebKit

final class PerRouteIconSchemeHandler: NSObject, WKURLSchemeHandler {
    private let cacheQueue = DispatchQueue(label: "dev.perroute.icon-cache")
    private let workQueue = DispatchQueue(label: "dev.perroute.icon-encode", qos: .userInitiated, attributes: .concurrent)
    private var pngCache: [String: Data] = [:]
    private var stoppedTasks = Set<ObjectIdentifier>()

    func webView(_ webView: WKWebView, start urlSchemeTask: WKURLSchemeTask) {
        guard let url = urlSchemeTask.request.url,
              let comps = URLComponents(url: url, resolvingAgainstBaseURL: false),
              let appPath = comps.queryItems?.first(where: { $0.name == "path" })?.value,
              appPath.hasSuffix(".app"),
              FileManager.default.fileExists(atPath: appPath)
        else {
            urlSchemeTask.didFailWithError(NSError(domain: "PerRouteIcon", code: 404))
            return
        }

        if let hit = cacheQueue.sync(execute: { pngCache[appPath] }) {
            respond(urlSchemeTask, url: url, png: hit)
            return
        }

        let taskId = ObjectIdentifier(urlSchemeTask)
        workQueue.async { [weak self] in
            guard let self else { return }
            let isStopped = self.cacheQueue.sync { self.stoppedTasks.remove(taskId) != nil }
            if isStopped { return }

            let png: Data? = autoreleasepool {
                let icon = NSWorkspace.shared.icon(forFile: appPath)
                icon.size = NSSize(width: 36, height: 36)
                guard let tiff = icon.tiffRepresentation,
                      let rep = NSBitmapImageRep(data: tiff) else {
                    return nil
                }
                return rep.representation(using: .png, properties: [:])
            }

            let cancelledAfter = self.cacheQueue.sync { self.stoppedTasks.remove(taskId) != nil }
            if cancelledAfter { return }

            guard let png else {
                urlSchemeTask.didFailWithError(NSError(domain: "PerRouteIcon", code: 500))
                return
            }
            self.cacheQueue.sync {
                if self.pngCache.count > 256 { self.pngCache.removeAll() }
                self.pngCache[appPath] = png
            }
            self.respond(urlSchemeTask, url: url, png: png)
        }
    }

    func webView(_ webView: WKWebView, stop urlSchemeTask: WKURLSchemeTask) {
        let taskId = ObjectIdentifier(urlSchemeTask)
        cacheQueue.sync { _ = stoppedTasks.insert(taskId) }
    }

    private func respond(_ task: WKURLSchemeTask, url: URL, png: Data) {
        let resp = HTTPURLResponse(
            url: url,
            statusCode: 200,
            httpVersion: "HTTP/1.1",
            headerFields: [
                "Content-Type": "image/png",
                "Content-Length": "\(png.count)",
                "Cache-Control": "max-age=3600",
            ]
        )!
        task.didReceive(resp)
        task.didReceive(png)
        task.didFinish()
    }
}

final class PerRouteHostController: NSObject, NSApplicationDelegate, NSWindowDelegate, NSMenuDelegate, WKScriptMessageHandler {
    private var window: NSWindow!
    private var webView: WKWebView!
    private var daemonProcess: Process?
    private var statusItem: NSStatusItem!
    private var statusSummaryItem: NSMenuItem!
    private var toggleConnectItem: NSMenuItem!
    private var disarmKillSwitchItem: NSMenuItem!
    private var pollTimer: Timer?
    private var lastConnecting = false
    private var lastConnected = false
    private var windowVisible = true
    private var menuActionInFlight = false
    private var trayImageCache: [String: NSImage] = [:]
    private var lastTrayVisualKey = ""
    private var lastTraySyncKey = ""
    private var cachedControlPort: UInt16 = 17899
    private var cachedToken: String = ""
    private let stateDir: URL
    private let repoCleanRoot: URL
    private let localSession: URLSession = {
        let cfg = URLSessionConfiguration.ephemeral
        cfg.waitsForConnectivity = false
        cfg.connectionProxyDictionary = [:]
        cfg.timeoutIntervalForRequest = 75
        cfg.httpMaximumConnectionsPerHost = 16
        return URLSession(configuration: cfg)
    }()

    override init() {
        let home = FileManager.default.homeDirectoryForCurrentUser
        self.stateDir = home.appendingPathComponent(".perroute-clean", isDirectory: true)
        if let resPath = Bundle.main.resourcePath {
            let bundledUi = URL(fileURLWithPath: resPath).appendingPathComponent("desktop-app/ui/index.html")
            if FileManager.default.fileExists(atPath: bundledUi.path) {
                self.repoCleanRoot = URL(fileURLWithPath: resPath)
                super.init()
                return
            }
        }
        let exeUrl = URL(fileURLWithPath: CommandLine.arguments[0]).deletingLastPathComponent()
        self.repoCleanRoot = exeUrl.deletingLastPathComponent().deletingLastPathComponent()
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.appearance = NSAppearance(named: .darkAqua)
        setupAppMainMenu()
        setupStatusBarMenu()
        ensureDaemonRunning()

        let contentController = WKUserContentController()
        contentController.add(self, name: "perroute")
        let bootToken = currentToken().replacingOccurrences(of: "\"", with: "")
        let bootScript = WKUserScript(
            source: "window.__PERROUTE_BOOT__={port:\(currentControlPort()),token:\"\(bootToken)\"};",
            injectionTime: .atDocumentStart,
            forMainFrameOnly: true
        )
        contentController.addUserScript(bootScript)
        let config = WKWebViewConfiguration()
        config.userContentController = contentController
        config.setURLSchemeHandler(PerRouteIconSchemeHandler(), forURLScheme: "perroute-icon")

        let rect = NSRect(x: 0, y: 0, width: 1160, height: 760)
        window = NSWindow(
            contentRect: rect,
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.title = "Egress — beta-1.0"
        window.minSize = NSSize(width: 1080, height: 680)
        window.appearance = NSAppearance(named: .darkAqua)
        window.titlebarAppearsTransparent = true
        if #available(macOS 11.0, *) {
            window.titlebarSeparatorStyle = .none
        }
        window.backgroundColor = NSColor(srgbRed: 9.0 / 255.0, green: 10.0 / 255.0, blue: 12.0 / 255.0, alpha: 1.0)
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.center()

        webView = WKWebView(frame: rect, configuration: config)
        webView.setValue(false, forKey: "drawsBackground")
        window.contentView = webView

        let uiUrl = resolveUiIndexUrl()
        let readRoot = uiUrl.deletingLastPathComponent()
        webView.loadFileURL(uiUrl, allowingReadAccessTo: readRoot)
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)

        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleWindowOcclusionChange),
            name: NSWindow.didChangeOcclusionStateNotification,
            object: window
        )

        refreshTrayState()
        scheduleNextPoll()
    }

    @objc private func handleWindowOcclusionChange() {
        let occluded = !(window?.occlusionState.contains(.visible) ?? true)
        windowVisible = !occluded
        webView?.evaluateJavaScript("window.__perrouteSetPowerSave && window.__perrouteSetPowerSave(\(occluded ? "true" : "false"));", completionHandler: nil)
        scheduleNextPoll()
    }

    private func scheduleNextPoll() {
        pollTimer?.invalidate()
        let interval: TimeInterval = (lastConnected || windowVisible) ? 12.0 : 45.0
        let t = Timer.scheduledTimer(withTimeInterval: interval, repeats: true) { [weak self] _ in
            self?.refreshTrayState()
        }
        t.tolerance = (lastConnected || windowVisible) ? 4.0 : 15.0
        pollTimer = t
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag {
            showMainWindow()
        }
        return true
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        windowVisible = false
        webView?.evaluateJavaScript("window.__perrouteSetPowerSave && window.__perrouteSetPowerSave(true);", completionHandler: nil)
        window.orderOut(nil)
        scheduleNextPoll()
        return false
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        pollTimer?.invalidate()
        guard isLoopbackTcpOpen(port: currentControlPort()) else { return .terminateNow }
        forwardToDaemon(method: "POST", path: "/shutdown", body: "{}") { [weak self] ok, code, text in
            DispatchQueue.main.async {
                guard ok, code == 200,
                      let status = try? JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any],
                      let enabled = status["killSwitch"] as? Bool else {
                    let alert = NSAlert()
                    alert.messageText = "Could not confirm network settings"
                    alert.informativeText = "Check Kill Switch before quitting. The background service may still be running."
                    alert.addButton(withTitle: "Keep Egress Open")
                    alert.addButton(withTitle: "Quit Anyway")
                    let quit = alert.runModal() == .alertSecondButtonReturn
                    if !quit { self?.scheduleNextPoll() }
                    sender.reply(toApplicationShouldTerminate: quit)
                    return
                }
                // The helper releases its rules when the owning daemon exits.
                if !enabled, let proc = self?.daemonProcess, proc.isRunning {
                    proc.terminate()
                }
                sender.reply(toApplicationShouldTerminate: true)
            }
        }
        return .terminateLater
    }

    private func setupAppMainMenu() {
        let mainMenu = NSMenu()

        let appMenuItem = NSMenuItem()
        let appMenu = NSMenu()
        appMenu.addItem(withTitle: "Open Egress", action: #selector(showMainWindow), keyEquivalent: "")
        appMenu.addItem(NSMenuItem.separator())
        appMenu.addItem(withTitle: "Quit Egress", action: #selector(quitEgress), keyEquivalent: "q")
        appMenuItem.submenu = appMenu
        mainMenu.addItem(appMenuItem)

        let editMenuItem = NSMenuItem()
        let editMenu = NSMenu(title: "Edit")
        editMenu.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editMenuItem.submenu = editMenu
        mainMenu.addItem(editMenuItem)

        let winMenuItem = NSMenuItem()
        let winMenu = NSMenu(title: "Window")
        winMenu.addItem(withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        winMenu.addItem(withTitle: "Close Window", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        winMenuItem.submenu = winMenu
        mainMenu.addItem(winMenuItem)

        NSApp.mainMenu = mainMenu
    }

    private enum TrayVisualState {
        case off
        case busy
        case split
        case all
        case error
    }

    private func setupStatusBarMenu() {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        updateStatusItemIcon(state: .off)

        let menu = NSMenu()
        statusSummaryItem = NSMenuItem(title: "Egress: Standby", action: nil, keyEquivalent: "")
        statusSummaryItem.isEnabled = false
        menu.addItem(statusSummaryItem)
        menu.addItem(NSMenuItem.separator())

        let showItem = NSMenuItem(title: "Open Dashboard", action: #selector(showMainWindow), keyEquivalent: "")
        showItem.target = self
        menu.addItem(showItem)

        toggleConnectItem = NSMenuItem(title: "Connect Shield", action: #selector(toggleConnectFromMenu), keyEquivalent: "")
        toggleConnectItem.target = self
        menu.addItem(toggleConnectItem)

        disarmKillSwitchItem = NSMenuItem(title: "Disarm Kill Switch Lock", action: #selector(disarmKillSwitchFromMenu), keyEquivalent: "")
        disarmKillSwitchItem.target = self
        disarmKillSwitchItem.isHidden = true
        menu.addItem(disarmKillSwitchItem)

        menu.addItem(NSMenuItem.separator())
        let quitItem = NSMenuItem(title: "Quit Egress", action: #selector(quitEgress), keyEquivalent: "")
        quitItem.target = self
        menu.addItem(quitItem)

        menu.delegate = self
        statusItem.menu = menu
    }

    func menuWillOpen(_ menu: NSMenu) {
        refreshTrayState()
    }

    private func loadTrayLogoImage(iconFile: String, fallbackColor: NSColor) -> NSImage {
        if let cached = trayImageCache[iconFile] {
            return cached
        }
        let iconUrl = repoCleanRoot.appendingPathComponent("browser-extension/src/icons/\(iconFile)")
        if let raw = NSImage(contentsOf: iconUrl) {
            let img = NSImage(size: NSSize(width: 18, height: 18), flipped: false) { rect in
                raw.draw(in: rect, from: .zero, operation: .sourceOver, fraction: 1.0)
                return true
            }
            img.isTemplate = false
            trayImageCache[iconFile] = img
            return img
        }
        let fallback = NSImage(size: NSSize(width: 18, height: 18), flipped: true) { rect in
            let bg = NSBezierPath(roundedRect: rect.insetBy(dx: 0.75, dy: 0.75), xRadius: 4.5, yRadius: 4.5)
            NSColor(calibratedRed: 0.09, green: 0.11, blue: 0.14, alpha: 1.0).setFill()
            bg.fill()
            NSColor(white: 1.0, alpha: 0.18).setStroke()
            bg.lineWidth = 0.8
            bg.stroke()

            let s = rect.width / 30.0
            let p = NSBezierPath()
            p.move(to: NSPoint(x: 2 * s, y: 9 * s))
            p.line(to: NSPoint(x: 9 * s, y: 2 * s))
            p.line(to: NSPoint(x: 27 * s, y: 2 * s))
            p.line(to: NSPoint(x: 22 * s, y: 9 * s))
            p.close()
            p.move(to: NSPoint(x: 2 * s, y: 11 * s))
            p.line(to: NSPoint(x: 23 * s, y: 11 * s))
            p.line(to: NSPoint(x: 18.5 * s, y: 17.5 * s))
            p.line(to: NSPoint(x: 10 * s, y: 17.5 * s))
            p.line(to: NSPoint(x: 10 * s, y: 21.5 * s))
            p.line(to: NSPoint(x: 27 * s, y: 21.5 * s))
            p.line(to: NSPoint(x: 22 * s, y: 28 * s))
            p.line(to: NSPoint(x: 8 * s, y: 28 * s))
            p.line(to: NSPoint(x: 2 * s, y: 22 * s))
            p.close()
            fallbackColor.setFill()
            p.fill()
            return true
        }
        fallback.isTemplate = false
            trayImageCache[iconFile] = fallback
            return fallback
        }

    private func updateStatusItemIcon(state: TrayVisualState, country: String = "") {
        let key = "\(state)|\(country)"
        if key == lastTrayVisualKey { return }
        lastTrayVisualKey = key
        guard let btn = statusItem?.button else { return }
        btn.title = ""
        btn.imagePosition = .imageOnly
        switch state {
        case .busy:
            btn.image = loadTrayLogoImage(iconFile: "icon-busy-32.png", fallbackColor: NSColor(calibratedRed: 0.98, green: 0.75, blue: 0.14, alpha: 1.0))
            btn.toolTip = "Egress — Connecting / Switching…"
        case .error:
            btn.image = loadTrayLogoImage(iconFile: "icon-err-32.png", fallbackColor: NSColor(calibratedRed: 0.96, green: 0.34, blue: 0.34, alpha: 1.0))
            btn.toolTip = "Egress — Leak Audit Warning / Review"
        case .split:
            btn.image = loadTrayLogoImage(iconFile: "icon-split-32.png", fallbackColor: NSColor(calibratedRed: 0.06, green: 0.65, blue: 0.91, alpha: 1.0))
            btn.toolTip = country.isEmpty ? "Egress — Protected (Split Per-App)" : "Egress — Split Shield (\(country))"
        case .all:
            btn.image = loadTrayLogoImage(iconFile: "icon-32.png", fallbackColor: NSColor(calibratedRed: 0.85, green: 1.0, blue: 0.33, alpha: 1.0))
            btn.toolTip = country.isEmpty ? "Egress — Protected (All Apps)" : "Egress — All Apps Shielded (\(country))"
        case .off:
            btn.image = loadTrayLogoImage(iconFile: "icon-off-32.png", fallbackColor: NSColor(calibratedRed: 0.39, green: 0.45, blue: 0.55, alpha: 1.0))
            btn.toolTip = "Egress — Standby (Direct)"
        }
    }

    @objc private func showMainWindow() {
        windowVisible = true
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        webView?.evaluateJavaScript("window.__perrouteSetPowerSave && window.__perrouteSetPowerSave(false);", completionHandler: nil)
        refreshTrayState()
        scheduleNextPoll()
    }

    private func extractDaemonError(ok: Bool, status: Int, text: String) -> String? {
        if ok && status < 400 { return nil }
        if let data = text.data(using: .utf8),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let err = obj["error"] as? String, !err.isEmpty {
            return err
        }
        return text.isEmpty ? "Request failed (\(status))" : text
    }

    private func encodeJsString(_ text: String) -> String {
        let safeTextData = (try? JSONSerialization.data(withJSONObject: [text])) ?? Data("[\"\"]".utf8)
        let wrapped = String(data: safeTextData, encoding: .utf8) ?? "[\"\"]"
        let inner = String(wrapped.dropFirst().dropLast())
        return inner
            .replacingOccurrences(of: "\u{2028}", with: "\\u2028")
            .replacingOccurrences(of: "\u{2029}", with: "\\u2029")
    }

    private func pushToastToWebView(_ message: String) {
        let inner = encodeJsString(message)
        webView?.evaluateJavaScript("window.__perrouteToast && window.__perrouteToast(\(inner));", completionHandler: nil)
    }

    private func pushDaemonStatusToWebView(_ jsonText: String) {
        let inner = encodeJsString(jsonText)
        webView?.evaluateJavaScript("window.__perrouteDaemonStatusPush && window.__perrouteDaemonStatusPush(\(inner));", completionHandler: nil)
    }

    @objc private func toggleConnectFromMenu() {
        if menuActionInFlight { return }
        menuActionInFlight = true
        let path = (lastConnected || lastConnecting) ? "/disconnect" : "/connect"
        updateStatusItemIcon(state: .busy)
        forwardToDaemon(method: "POST", path: path, body: "{}") { [weak self] ok, status, text in
            DispatchQueue.main.async {
                guard let self else { return }
                self.menuActionInFlight = false
                if let err = self.extractDaemonError(ok: ok, status: status, text: text) {
                    self.pushToastToWebView(err)
                    self.statusSummaryItem.title = "Egress: \(err.prefix(48))"
                } else if ok && status < 400 {
                    self.pushDaemonStatusToWebView(text)
                }
                self.refreshTrayState()
                self.webView?.evaluateJavaScript("window.__perrouteRefreshStatus && window.__perrouteRefreshStatus();", completionHandler: nil)
            }
        }
    }

    @objc private func disarmKillSwitchFromMenu() {
        if menuActionInFlight { return }
        menuActionInFlight = true
        updateStatusItemIcon(state: .busy)
        forwardToDaemon(method: "POST", path: "/killswitch/disarm", body: "{}") { [weak self] ok, status, text in
            DispatchQueue.main.async {
                guard let self else { return }
                self.menuActionInFlight = false
                if let err = self.extractDaemonError(ok: ok, status: status, text: text) {
                    self.pushToastToWebView(err)
                } else if ok && status < 400 {
                    self.pushDaemonStatusToWebView(text)
                }
                self.refreshTrayState()
                self.webView?.evaluateJavaScript("window.__perrouteRefreshStatus && window.__perrouteRefreshStatus();", completionHandler: nil)
            }
        }
    }

    @objc private func quitEgress() {
        NSApp.terminate(nil)
    }

    private func refreshTrayState() {
        forwardToDaemon(method: "GET", path: "/status", body: nil) { [weak self] ok, status, text in
            guard let self, ok, status == 200,
                  let data = text.data(using: .utf8),
                  let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
                return
            }
            let connected = (obj["connected"] as? Bool) ?? false
            let connecting = (obj["connectingInProgress"] as? Bool) ?? false
            let disconnecting = (obj["disconnecting"] as? Bool) ?? false
            let protectedOk = (obj["protected"] as? Bool) ?? false
            let upstreamReachable = (obj["upstreamReachable"] as? Bool) ?? true
            let ksFailed = (obj["killSwitchError"] as? Bool) ?? false
            let ksTripped = (obj["killSwitchTripped"] as? Bool) ?? false
            let ksPf = (obj["killSwitchPfActive"] as? Bool) ?? false
            let ksSplit = (obj["killSwitchSplitActive"] as? Bool) ?? false
            let mode = (obj["mode"] as? String) ?? "split"
            let emptySplit = mode == "split" && (obj["appCount"] as? Int) == 0
            let mainServerId = (obj["mainServerId"] as? String) ?? ""
            let pingInProgress = (obj["pingInProgress"] as? Bool) ?? false
            let stateSeq = (obj["stateSeq"] as? NSNumber)?.int64Value ?? 0
            let geo = obj["geo"] as? [String: Any]
            let cc = (geo?["country"] as? String) ?? ""
            let syncKey = "\(connecting)|\(connected)|\(protectedOk)|\(upstreamReachable)|\(ksFailed)|\(ksTripped)|\(ksPf)|\(ksSplit)|\(mode)|\(mainServerId)|\(pingInProgress)|\(stateSeq)"
            DispatchQueue.main.async {
                let changedConn = (self.lastConnected != connected)
                let changedSync = (self.lastTraySyncKey != syncKey)
                self.lastConnecting = connecting
                self.lastConnected = connected
                self.lastTraySyncKey = syncKey
                let ksLocked = ksFailed || ksTripped || ksPf || (!connected && ksSplit)
                self.disarmKillSwitchItem.isHidden = connecting || !ksLocked
                if disconnecting {
                    self.updateStatusItemIcon(state: .busy)
                    self.statusSummaryItem.title = "Egress: Restoring network…"
                    self.toggleConnectItem.title = "Disconnecting…"
                } else if connecting {
                    self.updateStatusItemIcon(state: .busy)
                    self.statusSummaryItem.title = "Egress: Connecting…"
                    self.toggleConnectItem.title = "Cancel Connection"
                } else if ksFailed {
                    self.updateStatusItemIcon(state: .error, country: cc)
                    self.statusSummaryItem.title = "Egress: Kill Switch error"
                    self.toggleConnectItem.title = connected ? "Disconnect" : "Connect Shield"
                } else if ksTripped || (!connected && (ksPf || ksSplit)) {
                    self.updateStatusItemIcon(state: .error, country: cc)
                    self.statusSummaryItem.title = ksSplit && !ksPf
                        ? "Egress: Split Apps Locked"
                        : "Egress: Kill Switch Locked"
                    self.toggleConnectItem.title = "Connect Shield"
                } else if connected && !upstreamReachable {
                    self.updateStatusItemIcon(state: .error, country: cc)
                    self.statusSummaryItem.title = ksLocked ? "Egress: Offline (Tunnel Locked)" : "Egress: Tunnel Unreachable"
                    self.toggleConnectItem.title = "Disconnect Shield"
                } else if connected && emptySplit {
                    self.updateStatusItemIcon(state: .split, country: cc)
                    self.statusSummaryItem.title = "Egress: Proxy only · No apps selected"
                    self.toggleConnectItem.title = "Disconnect Shield"
                } else if connected && protectedOk {
                    self.updateStatusItemIcon(state: mode == "split" ? .split : .all, country: cc)
                    let modeTag = mode == "split" ? "Split" : "All Apps"
                    self.statusSummaryItem.title = cc.isEmpty ? "Egress: Protected (\(modeTag))" : "Egress: \(modeTag) · \(cc)"
                    self.toggleConnectItem.title = "Disconnect Shield"
                } else if connected {
                    self.updateStatusItemIcon(state: .error, country: cc)
                    self.statusSummaryItem.title = "Egress: Connected (Review Audit)"
                    self.toggleConnectItem.title = "Disconnect Shield"
                } else {
                    self.updateStatusItemIcon(state: .off)
                    self.statusSummaryItem.title = "Egress: Standby"
                    self.toggleConnectItem.title = "Connect Shield"
                }
                if changedSync && self.windowVisible {
                    self.pushDaemonStatusToWebView(text)
                }
                if changedConn {
                    self.scheduleNextPoll()
                }
            }
        }
    }

    private func resolveUiIndexUrl() -> URL {
        repoCleanRoot.appendingPathComponent("desktop-app/ui/index.html")
    }

    private func resolveCliBinary() -> URL? {
        let candidates: [URL?] = [
            Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent("perroute-cli"),
            repoCleanRoot.appendingPathComponent("target/release/perroute-cli"),
            repoCleanRoot.appendingPathComponent("target/debug/perroute-cli"),
        ]
        for c in candidates.compactMap({ $0 }) {
            if FileManager.default.isExecutableFile(atPath: c.path) {
                return c
            }
        }
        return nil
    }

    private func resolveCoreBinary() -> URL? {
        let candidates: [URL?] = [
            Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent("xray"),
            repoCleanRoot.deletingLastPathComponent().appendingPathComponent("tools/xray/macos-arm64/xray"),
        ]
        for c in candidates.compactMap({ $0 }) {
            if FileManager.default.isExecutableFile(atPath: c.path) {
                return c
            }
        }
        return nil
    }

    private func ensureDaemonRunning() {
        let port = currentControlPort()
        if isLoopbackTcpOpen(port: port) {
            return
        }
        guard let cli = resolveCliBinary() else {
            return
        }
        let proc = Process()
        proc.executableURL = cli
        var args = ["daemon", "--control-port", "\(port)"]
        if let core = resolveCoreBinary() {
            args.append(contentsOf: ["--core", core.path])
        }
        proc.arguments = args
        proc.standardOutput = FileHandle.nullDevice
        proc.standardError = FileHandle.nullDevice
        do {
            try proc.run()
            self.daemonProcess = proc
            // Wait only briefly for daemon socket bind on background/fast loop without freezing AppKit UI.
            DispatchQueue.global(qos: .userInitiated).async { [weak self] in
                for _ in 0..<20 {
                    if self?.isLoopbackTcpOpen(port: port) == true {
                        DispatchQueue.main.async {
                            self?.refreshTrayState()
                        }
                        break
                    }
                    Thread.sleep(forTimeInterval: 0.04)
                }
            }
        } catch {
            NSLog("Failed to start perroute-cli daemon: \(error)")
        }
    }

    private func isLoopbackTcpOpen(port: UInt16) -> Bool {
        let fd = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { return false }
        defer { Darwin.close(fd) }
        var tv = timeval(tv_sec: 0, tv_usec: 50_000)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = port.bigEndian
        addr.sin_addr.s_addr = inet_addr("127.0.0.1")
        let res = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.connect(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        return res == 0
    }

    private func currentControlPort() -> UInt16 {
        let stateFile = stateDir.appendingPathComponent("perroute-state.json")
        if let data = try? Data(contentsOf: stateFile),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let p = obj["controlPort"] as? Int, p > 0 && p <= 65535 {
            cachedControlPort = UInt16(p)
        }
        return cachedControlPort
    }

    private func currentToken(forceReload: Bool = false) -> String {
        if !forceReload && !cachedToken.isEmpty {
            return cachedToken
        }
        let tokenFile = stateDir.appendingPathComponent("control-token")
        let tok = (try? String(contentsOf: tokenFile, encoding: .utf8))?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if !tok.isEmpty { cachedToken = tok }
        return tok
    }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let dict = message.body as? [String: Any],
              let reqId = dict["id"] as? Int,
              let method = dict["method"] as? String,
              let path = dict["path"] as? String else {
            return
        }
        let body = dict["body"] as? String
        if path == "/connect" || path == "/disconnect" || path == "/servers/select" || path == "/mode" {
            DispatchQueue.main.async {
                self.updateStatusItemIcon(state: .busy)
            }
        }
        forwardToDaemon(method: method, path: path, body: body) { ok, status, text in
            let innerJsonString = self.encodeJsString(text)
            let js = "window.__perrouteNativeReply(\(reqId), \(ok ? "true" : "false"), \(status), \(innerJsonString));"
            DispatchQueue.main.async {
                self.webView.evaluateJavaScript(js) { _, evalErr in
                    if let evalErr {
                        NSLog("WKWebView evaluateJavaScript failed for \(path): \(evalErr.localizedDescription)")
                        let fallback = "window.__perrouteNativeReply(\(reqId), false, 500, \"Native bridge evaluation error\"); window.__perrouteRefreshStatus && window.__perrouteRefreshStatus();"
                        self.webView.evaluateJavaScript(fallback, completionHandler: nil)
                    }
                }
                if ["/connect", "/disconnect", "/leak-audit", "/mode", "/settings", "/servers/select", "/killswitch/lock", "/killswitch/disarm", "/tun/install-helper", "/apps", "/apps/remove"].contains(path) {
                    self.refreshTrayState()
                }
            }
        }
    }

    private func forwardToDaemon(method: String, path: String, body: String?, allowTokenRetry: Bool = true, completion: @escaping (Bool, Int, String) -> Void) {
        let port = currentControlPort()
        guard let url = URL(string: "http://127.0.0.1:\(port)\(path)") else {
            completion(false, 400, "Invalid path")
            return
        }
        var req = URLRequest(url: url)
        req.httpMethod = method
        req.timeoutInterval = 75
        req.setValue(currentToken(), forHTTPHeaderField: "X-PerRoute-Token")
        if let body {
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = body.data(using: .utf8)
        }
        localSession.dataTask(with: req) { [weak self] data, resp, err in
            if let err {
                completion(false, 0, err.localizedDescription)
                return
            }
            let status = (resp as? HTTPURLResponse)?.statusCode ?? 500
            if status == 401 && allowTokenRetry, let self {
                _ = self.currentToken(forceReload: true)
                self.forwardToDaemon(method: method, path: path, body: body, allowTokenRetry: false, completion: completion)
                return
            }
            let text = data.flatMap { String(data: $0, encoding: .utf8) } ?? "{}"
            completion(true, status, text)
        }.resume()
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let delegate = PerRouteHostController()
app.delegate = delegate
app.run()
