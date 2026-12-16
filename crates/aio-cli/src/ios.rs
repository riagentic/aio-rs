//! `ax build <app> --ios` (aio's `ios-client`): the Xcode project of a thin
//! client for iPhone and iPad, `dist/<id>-ios/`. Its one screen is a
//! WKWebView that opens a bundled page asking for the server (the app's
//! `[client] server` first, then the last ones used) and goes there; the
//! server's own page pairs the device ([`aio::http`]'s pairing page) and
//! serves the app. No Rust runs on the phone: the app's server runs
//! elsewhere. The project is written on any machine; building and signing
//! it needs Xcode (an Apple ID for a device). On a Mac with Xcode a
//! simulator build is made too. Without any of it, a phone uses the same
//! server page in Safari, added to its Home Screen.
use crate::build::App;
use std::path::{Path, PathBuf};

/// The line every generated `ViewController.swift` starts its doc with.
pub const SIGN: &str = "/// The aio-rs iOS client";

const APP_DELEGATE: &str = r#"import UIKit

@main
class AppDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        let window = UIWindow(frame: UIScreen.main.bounds)
        window.rootViewController = ViewController()
        window.makeKeyAndVisible()
        self.window = window
        return true
    }
}
"#;

const VIEW_CONTROLLER: &str = r##"import UIKit
import WebKit

/// The aio-rs iOS client: a WKWebView that opens the bundled page
/// (`www/index.html`), which asks for the app's server and goes there. The
/// server's own page pairs this device; its cookie keeps it paired. No Rust
/// runs here: the app's server runs elsewhere.
class ViewController: UIViewController, WKNavigationDelegate, WKUIDelegate {
    private var webView: WKWebView!
    private var index: URL!

    override func viewDidLoad() {
        super.viewDidLoad()
        let config = WKWebViewConfiguration()
        config.allowsInlineMediaPlayback = true
        // The page's storage (the servers used) and the server's cookie (the pairing) are kept.
        config.websiteDataStore = WKWebsiteDataStore.default()
        webView = WKWebView(frame: view.bounds, configuration: config)
        webView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        webView.navigationDelegate = self
        webView.uiDelegate = self
        webView.allowsBackForwardNavigationGestures = true
        if #available(iOS 16.4, *) {
            #if DEBUG
            webView.isInspectable = true
            #endif
        }
        view.addSubview(webView)
        guard let index = Bundle.main.url(forResource: "index", withExtension: "html", subdirectory: "www") else {
            fatalError("www/index.html is missing from the bundle: write the project again with ax build --ios")
        }
        self.index = index
        webView.loadFileURL(index, allowingReadAccessTo: index.deletingLastPathComponent())
    }

    /// Back to the bundled page, saying why in its hash.
    private func showForm(_ why: String) {
        guard let url = URL(string: "#" + why, relativeTo: index) else { return }
        webView.loadFileURL(url.absoluteURL, allowingReadAccessTo: index.deletingLastPathComponent())
    }

    // A server that can't be reached: the form, saying so. A load this view
    // cancelled itself (a newer navigation) is not one.
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        let e = error as NSError
        guard e.domain == NSURLErrorDomain, e.code != NSURLErrorCancelled else { return }
        guard let failed = e.userInfo[NSURLErrorFailingURLErrorKey] as? URL, !failed.isFileURL else { return }
        showForm("unreachable")
    }

    // Camera and microphone for a page that asks (a code scanner): iOS asks the person.
    @available(iOS 15.0, *)
    func webView(
        _ webView: WKWebView,
        requestMediaCapturePermissionFor origin: WKSecurityOrigin,
        initiatedByFrame frame: WKFrameInfo,
        type: WKMediaCaptureType,
        decisionHandler: @escaping (WKPermissionDecision) -> Void
    ) {
        decisionHandler(.prompt)
    }

    // A link the page opens in a new window stays in this view.
    func webView(
        _ webView: WKWebView,
        createWebViewWith configuration: WKWebViewConfiguration,
        for navigationAction: WKNavigationAction,
        windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        if navigationAction.targetFrame == nil {
            webView.load(navigationAction.request)
        }
        return nil
    }
}
"##;

/// The standalone app's screen: the app's web build served from the bundle
/// over loopback to a WKWebView, by a tiny HTTP server in this file. No
/// server elsewhere, no network: the app's cells run in the page's own wasm.
const STANDALONE_VIEW_CONTROLLER: &str = r##"/// The aio-rs iOS client
import Network
import UIKit
import WebKit

/// The aio-rs iOS client, standalone: the app's web build bundled in `www`
/// (`ax build <app> --ios --standalone`) served on 127.0.0.1 to the app's
/// WKWebView. Everything runs on the phone.
class ViewController: UIViewController, WKUIDelegate {
    private var webView: WKWebView!
    private var server: LocalServer!

    override func viewDidLoad() {
        super.viewDidLoad()
        let config = WKWebViewConfiguration()
        config.allowsInlineMediaPlayback = true
        config.websiteDataStore = WKWebsiteDataStore.default()
        webView = WKWebView(frame: view.bounds, configuration: config)
        webView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        webView.uiDelegate = self
        webView.allowsBackForwardNavigationGestures = true
        if #available(iOS 16.4, *) {
            #if DEBUG
            webView.isInspectable = true
            #endif
        }
        view.addSubview(webView)
        guard let www = Bundle.main.resourceURL?.appendingPathComponent("www") else {
            fatalError("www is missing from the bundle: write the project again with ax build --ios --standalone")
        }
        server = LocalServer(root: www)
        server.start { [weak self] port in
            DispatchQueue.main.async {
                guard let self = self, let url = URL(string: "http://127.0.0.1:\(port)/") else { return }
                self.webView.load(URLRequest(url: url))
            }
        }
    }

    // Camera and microphone for a page that asks (a code scanner): iOS asks the person.
    @available(iOS 15.0, *)
    func webView(
        _ webView: WKWebView,
        requestMediaCapturePermissionFor origin: WKSecurityOrigin,
        initiatedByFrame frame: WKFrameInfo,
        type: WKMediaCaptureType,
        decisionHandler: @escaping (WKPermissionDecision) -> Void
    ) {
        decisionHandler(.prompt)
    }

    // A link the page opens in a new window stays in this view.
    func webView(
        _ webView: WKWebView,
        createWebViewWith configuration: WKWebViewConfiguration,
        for navigationAction: WKNavigationAction,
        windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        if navigationAction.targetFrame == nil {
            webView.load(navigationAction.request)
        }
        return nil
    }
}

/// Serves `root`'s files on 127.0.0.1, a free port, for the app's page.
final class LocalServer {
    private let root: URL
    private let queue = DispatchQueue(label: "aio.local-server")
    private var listener: NWListener?
    private var port: UInt16?

    init(root: URL) {
        self.root = root.standardizedFileURL
    }

    func start(_ ready: @escaping (UInt16) -> Void) {
        do {
            let params = NWParameters.tcp
            params.allowLocalEndpointReuse = true
            params.requiredLocalEndpoint = NWEndpoint.hostPort(host: "127.0.0.1", port: .any)
            let l = try NWListener(using: params)
            listener = l
            l.newConnectionHandler = { [weak self] c in self?.handle(c) }
            l.stateUpdateHandler = { [weak self] state in
                if case .ready = state, let p = self?.listener?.port?.rawValue, let self = self, self.port == nil {
                    self.port = p
                    ready(p)
                }
            }
            l.start(queue: queue)
        } catch {
            NSLog("aio: local server could not start: \(error)")
        }
    }

    private func handle(_ c: NWConnection) {
        c.start(queue: queue)
        receive(c, buffer: Data())
    }

    private func receive(_ c: NWConnection, buffer: Data) {
        c.receive(minimumIncompleteLength: 1, maximumLength: 64 * 1024) { [weak self] data, _, done, err in
            guard let self = self else { c.cancel(); return }
            var buf = buffer
            if let data = data { buf.append(data) }
            if let end = buf.range(of: Data("\r\n\r\n".utf8)) {
                self.respond(c, request: buf[..<end.lowerBound])
                return
            }
            if done || err != nil || buf.count > 1 << 20 {
                c.cancel()
                return
            }
            self.receive(c, buffer: buf)
        }
    }

    private func respond(_ c: NWConnection, request: Data) {
        guard let text = String(data: request, encoding: .utf8),
              let line = text.split(separator: "\r\n", maxSplits: 1, omittingEmptySubsequences: false).first else {
            send(c, status: "400 Bad Request", type: "text/plain", body: Data("bad request".utf8))
            return
        }
        let parts = line.split(separator: " ")
        guard parts.count >= 2 else {
            send(c, status: "400 Bad Request", type: "text/plain", body: Data("bad request".utf8))
            return
        }
        let raw = String(parts[1]).split(separator: "?", maxSplits: 1, omittingEmptySubsequences: false).first.map(String.init) ?? "/"
        let decoded = raw.removingPercentEncoding ?? raw
        if decoded.split(separator: "/").contains("..") || decoded.contains("\0") {
            send(c, status: "404 Not Found", type: "text/plain", body: Data("not found".utf8))
            return
        }
        var relative = decoded.hasPrefix("/") ? String(decoded.dropFirst()) : decoded
        if relative.isEmpty { relative = "index.html" }
        var file = root.appendingPathComponent(relative).standardizedFileURL
        if !file.path.hasPrefix(root.path + "/") && file.path != root.path {
            send(c, status: "404 Not Found", type: "text/plain", body: Data("not found".utf8))
            return
        }
        var isDir: ObjCBool = false
        if !FileManager.default.fileExists(atPath: file.path, isDirectory: &isDir) || isDir {
            // The app's client-side routes fall back to its index page.
            if !relative.contains(".") { file = root.appendingPathComponent("index.html") } else {
                send(c, status: "404 Not Found", type: "text/plain", body: Data("not found".utf8))
                return
            }
        }
        guard let body = try? Data(contentsOf: file) else {
            send(c, status: "404 Not Found", type: "text/plain", body: Data("not found".utf8))
            return
        }
        send(c, status: "200 OK", type: mime(file.pathExtension.lowercased()), body: body)
    }

    private func send(_ c: NWConnection, status: String, type: String, body: Data) {
        let head = "HTTP/1.1 \(status)\r\nContent-Type: \(type)\r\nContent-Length: \(body.count)\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        var out = Data(head.utf8)
        out.append(body)
        c.send(content: out, completion: .contentProcessed { _ in c.cancel() })
    }

    private func mime(_ ext: String) -> String {
        switch ext {
        case "html": return "text/html; charset=utf-8"
        case "js", "mjs": return "text/javascript; charset=utf-8"
        case "css": return "text/css; charset=utf-8"
        case "wasm": return "application/wasm"
        case "json", "webmanifest": return "application/json"
        case "png": return "image/png"
        case "svg": return "image/svg+xml"
        case "ico": return "image/x-icon"
        case "woff2": return "font/woff2"
        case "txt": return "text/plain; charset=utf-8"
        default: return "application/octet-stream"
        }
    }
}
"##;

const INFO_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleDisplayName</key>
	<string>{NAME}</string>
	<key>CFBundleExecutable</key>
	<string>$(EXECUTABLE_NAME)</string>
	<key>CFBundleIdentifier</key>
	<string>$(PRODUCT_BUNDLE_IDENTIFIER)</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>{NAME}</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>$(MARKETING_VERSION)</string>
	<key>CFBundleVersion</key>
	<string>$(CURRENT_PROJECT_VERSION)</string>
	<key>LSRequiresIPhoneOS</key>
	<true/>
	<key>UILaunchScreen</key>
	<dict/>
	<key>UISupportedInterfaceOrientations</key>
	<array>
		<string>UIInterfaceOrientationPortrait</string>
		<string>UIInterfaceOrientationLandscapeLeft</string>
		<string>UIInterfaceOrientationLandscapeRight</string>
	</array>
	<key>UISupportedInterfaceOrientations~ipad</key>
	<array>
		<string>UIInterfaceOrientationPortrait</string>
		<string>UIInterfaceOrientationPortraitUpsideDown</string>
		<string>UIInterfaceOrientationLandscapeLeft</string>
		<string>UIInterfaceOrientationLandscapeRight</string>
	</array>
	<key>NSCameraUsageDescription</key>
	<string>Used only when a page of this app asks to scan a code.</string>
	<key>NSMicrophoneUsageDescription</key>
	<string>Used only when a page of this app asks to record.</string>
	<key>NSLocalNetworkUsageDescription</key>
	<string>Connects to the app's server, which may be on your local network.</string>
	<key>NSAppTransportSecurity</key>
	<dict>
		<key>NSAllowsArbitraryLoads</key>
		<{ARBITRARY}/>
		<key>NSAllowsLocalNetworking</key>
		<true/>
	</dict>
</dict>
</plist>
"#;

const ASSETS: &str = "{\n  \"info\" : {\n    \"author\" : \"xcode\",\n    \"version\" : 1\n  }\n}\n";

const APP_ICON: &str = "{\n  \"images\" : [\n    {\n      \"filename\" : \"icon-1024.png\",\n      \"idiom\" : \"universal\",\n      \"platform\" : \"ios\",\n      \"size\" : \"1024x1024\"\n    }\n  ],\n  \"info\" : {\n    \"author\" : \"xcode\",\n    \"version\" : 1\n  }\n}\n";

/// The bundled page: the server to open (the baked one, the last used
/// first), and why it is shown again (its hash).
const INDEX: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<meta name="aio-server" content="{SERVER}">
<meta name="color-scheme" content="light dark">
<title>{NAME}</title>
<style>
body { font: 17px/1.4 -apple-system, system-ui, sans-serif; margin: 0; min-height: 100vh; display: grid; place-items: center; }
main { width: min(22rem, 100% - 2rem); }
input, button { font: inherit; width: 100%; box-sizing: border-box; padding: .7rem; margin-top: .5rem; border-radius: 10px; }
input { border: 1px solid #8888; }
button { border: 0; background: #0a64d8; color: #fff; }
#why { color: #c4321f; min-height: 1.4em; }
li button { background: none; color: inherit; text-align: left; padding: .4rem 0; }
ul { list-style: none; padding: 0; }
</style>
</head>
<body>
<main>
<h1>{NAME}</h1>
<form id="f">
<label for="a">Server</label>
<input id="a" placeholder="192.168.1.50:8100" autocapitalize="off" autocorrect="off" spellcheck="false" inputmode="url" required>
<button type="submit">Connect</button>
</form>
<p id="why" role="alert"></p>
<ul id="recent"></ul>
</main>
<script>
"use strict";
const baked = document.querySelector("meta[name=aio-server]").content;
const saved = JSON.parse(localStorage.getItem("aio.servers") || "[]");
const say = (t) => { document.getElementById("why").textContent = t; };
const origin = (a) => {
  a = a.trim();
  if (!/^[a-z]+:\/\//i.test(a)) a = "http://" + a;
  return new URL(a.replace(/^ws(s?):/i, "http$1:")).origin;
};
function go(a) {
  let u;
  try { u = origin(a); } catch { return say("Not an address: " + a); }
  localStorage.setItem("aio.servers", JSON.stringify([u, ...saved.filter((s) => s !== u)].slice(0, 5)));
  location.href = u + "/";
}
document.getElementById("f").addEventListener("submit", (e) => { e.preventDefault(); go(document.getElementById("a").value); });
for (const s of saved) {
  const b = Object.assign(document.createElement("button"), { type: "button", textContent: s });
  b.addEventListener("click", () => go(s));
  const li = document.createElement("li");
  li.append(b);
  document.getElementById("recent").append(li);
}
document.getElementById("a").value = saved[0] || baked;
const why = { unreachable: "Can't reach that server: is it running, and this device on its network?" }[location.hash.slice(1)];
if (why) say(why);
else if (saved[0] || baked) go(saved[0] || baked);
</script>
</body>
</html>
"#;

/// The Xcode project (one target, `App`; Xcode 15's format).
const PBXPROJ: &str = include_str!("ios.pbxproj");

/// `MARKETING_VERSION` for build version `v`: Apple takes one to three
/// numbers and nothing else (`1.2.3-beta` → `1.2.3`) (pure).
pub fn marketing(v: &str) -> String {
    let nums: Vec<&str> =
        v.split(['-', '+']).next().unwrap_or("").split('.').take(3).take_while(|n| n.parse::<u32>().is_ok()).collect();
    if nums.is_empty() { "0".into() } else { nums.join(".") }
}

/// Text inside a plist `<string>` or the page's HTML (pure).
fn xml(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\t' || *c == '\n')
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The project's files for `app` as `bundle_id`, its build number `code`
/// and its baked server `server` (none: the person types one) (pure). A
/// baked `https://` server keeps App Transport Security strict; else any
/// address the person types must load (a LAN server is plain http).
pub fn files(app: &App, bundle_id: &str, code: u32, server: Option<&str>) -> Vec<(String, String)> {
    files_with(app, bundle_id, code, server, false)
}

/// The project for a standalone iOS app (`--ios --standalone`): the same
/// Xcode target, with the web build bundled in `www` and served on loopback
/// by [`STANDALONE_VIEW_CONTROLLER`].
pub fn standalone_files(app: &App, bundle_id: &str, code: u32) -> Vec<(String, String)> {
    files_with(app, bundle_id, code, None, true)
}

fn files_with(app: &App, bundle_id: &str, code: u32, server: Option<&str>, standalone: bool) -> Vec<(String, String)> {
    let name = xml(&app.name);
    let arbitrary = if standalone {
        "true".to_string()
    } else if server.is_some_and(|s| s.starts_with("https://")) {
        "false".to_string()
    } else {
        "true".to_string()
    };
    let project = PBXPROJ
        .replace("{BUNDLE_ID}", bundle_id)
        .replace("{VERSION}", &marketing(&app.version))
        .replace("{CODE}", &code.to_string());
    let mut out = vec![
        ("App.xcodeproj/project.pbxproj".to_string(), project),
        ("App/AppDelegate.swift".to_string(), APP_DELEGATE.into()),
        (
            "App/ViewController.swift".to_string(),
            if standalone { STANDALONE_VIEW_CONTROLLER } else { VIEW_CONTROLLER }.into(),
        ),
        ("App/Info.plist".to_string(), INFO_PLIST.replace("{NAME}", &name).replace("{ARBITRARY}", &arbitrary)),
        ("App/Assets.xcassets/Contents.json".to_string(), ASSETS.into()),
        ("App/Assets.xcassets/AppIcon.appiconset/Contents.json".to_string(), APP_ICON.into()),
    ];
    if !standalone {
        out.push((
            "App/www/index.html".to_string(),
            INDEX.replace("{NAME}", &name).replace("{SERVER}", &xml(server.unwrap_or(""))),
        ));
    }
    out
}

/// `ax build <app> --ios`: the project in `dist/<id>-ios/` (one an earlier
/// build wrote is replaced, never another folder); on a Mac with Xcode, a
/// simulator build of it too. With `standalone`, the app's web build is
/// bundled and served on loopback, so the phone needs no server; only a
/// standalone app (`[app] mode = "standalone"`) can run entirely on it.
/// What was made, and the folder.
pub fn build(name: &str, standalone: bool) -> Result<(String, PathBuf), String> {
    let meta = crate::dev::metadata()?;
    let pkg = crate::dev::locate(&meta, name)?;
    let (app, cfg) = crate::build::app_of(&pkg)?;
    if standalone && cfg.app.mode != aio::config::Mode::Standalone {
        return Err(format!(
            "--standalone bundles the app's web build: [app] mode is {:?}, not standalone; use a standalone app, \
             or build the thin client without --standalone",
            cfg.app.mode
        ));
    }
    let bundle_id = cfg.mac_bundle_id();
    if !aio::config::bundle_id_ok(&bundle_id) {
        return Err(format!(
            "{bundle_id} is no bundle id (letters, digits and -, two or more dot-separated parts): set [build.macos] bundle_id"
        ));
    }
    let root = meta["workspace_root"].as_str().ok_or("cargo metadata: no workspace_root")?;
    let out = crate::build::dist(Path::new(root), &cfg).join(format!("{}-ios", app.id));
    let mark = out.join("App/ViewController.swift");
    if out.exists() && !std::fs::read_to_string(&mark).is_ok_and(|s| s.contains(SIGN)) {
        return Err(format!("{}: a folder ax build --ios didn't write: move it away", out.display()));
    }
    let web = if standalone {
        let (_, web) = crate::web::build(name, false)?;
        Some(web)
    } else {
        None
    };
    _ = std::fs::remove_dir_all(&out);
    let code = crate::android::version_code(&app.version)?;
    let e = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let project = if standalone {
        standalone_files(&app, &bundle_id, code)
    } else {
        files(&app, &bundle_id, code, cfg.client.server.as_deref())
    };
    for (rel, text) in project {
        let to = out.join(rel);
        std::fs::create_dir_all(to.parent().ok_or("no folder")?).map_err(|x| e(&to, x))?;
        std::fs::write(&to, text).map_err(|x| e(&to, x))?;
    }
    if let Some(web) = &web {
        copy_dir(web, &out.join("App/www")).map_err(|x| e(web, x))?;
    }
    // The App Store's 1024 px icon: the app's own, else its monogram, opaque.
    let own = app.icon.as_ref().map(|p| std::fs::read(p).map_err(|x| e(p, x))).transpose()?;
    let icon = crate::icon::ios_icon(own.as_deref(), crate::build::label(&app), cfg.hue())?;
    let to = out.join("App/Assets.xcassets/AppIcon.appiconset/icon-1024.png");
    std::fs::write(&to, icon).map_err(|x| e(&to, x))?;
    let said = match standalone {
        true => format!(
            "{} (standalone Xcode project, {bundle_id} {}; the app's web build bundled, no server): open App.xcodeproj \
             in Xcode on a Mac, pick your team, run it on a phone or Archive it",
            out.display(),
            marketing(&app.version)
        ),
        false => format!(
            "{} (Xcode project, {bundle_id} {}): open App.xcodeproj in Xcode on a Mac, pick your team, run it on a \
             phone or Archive it; without Xcode, open the server's address in Safari and add it to the Home Screen",
            out.display(),
            marketing(&app.version)
        ),
    };
    Ok((simulator(&out).map_or(said.clone(), |s| format!("{said}\n{s}")), out))
}

/// Copy every file of `from` into `to`, making folders as needed.
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type()?.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// On a Mac with Xcode's iOS simulator SDK: the project built for it,
/// unsigned (a device build is signed by its developer's team in Xcode).
fn simulator(project: &Path) -> Option<String> {
    let sdk = std::process::Command::new("xcrun").args(["--sdk", "iphonesimulator", "--show-sdk-path"]).output();
    if !cfg!(target_os = "macos") || !sdk.is_ok_and(|o| o.status.success()) {
        return None;
    }
    let derived = project.with_extension("derived");
    let o = std::process::Command::new("xcodebuild")
        .arg("-project")
        .arg(project.join("App.xcodeproj"))
        .args(["-scheme", "App", "-configuration", "Release", "-sdk", "iphonesimulator", "-derivedDataPath"])
        .arg(&derived)
        .args(["CODE_SIGNING_ALLOWED=NO", "build"])
        .output();
    Some(match o {
        Ok(o) if o.status.success() => {
            format!(
                "{} (simulator, unsigned)",
                derived.join("Build/Products/Release-iphonesimulator/App.app").display()
            )
        }
        Ok(o) => format!("xcodebuild failed: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("")),
        Err(e) => format!("xcodebuild: {e}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App {
            id: "notes".into(),
            name: "Notes & <Co>".into(),
            version: "1.2.3-beta.4".into(),
            icon: None,
            schemes: vec![],
        }
    }

    #[test]
    fn the_project_is_complete_named_and_versioned_for_xcode() {
        let f = files(&app(), "aio.rt.notes", 102000003, None);
        let get = |p: &str| f.iter().find(|(n, _)| n == p).map(|(_, t)| t.as_str()).unwrap();
        let names: Vec<&str> = f.iter().map(|(n, _)| n.as_str()).collect();
        for p in
            ["App.xcodeproj/project.pbxproj", "App/AppDelegate.swift", "App/ViewController.swift", "App/www/index.html"]
        {
            assert!(names.contains(&p), "{p}");
        }
        let pbx = get("App.xcodeproj/project.pbxproj");
        assert!(
            pbx.contains("PRODUCT_BUNDLE_IDENTIFIER = \"aio.rt.notes\";")
                && pbx.contains("MARKETING_VERSION = \"1.2.3\";")
        );
        assert!(pbx.contains("CURRENT_PROJECT_VERSION = 102000003;"), "{pbx}");
        assert!(!pbx.contains("{BUNDLE_ID}") && !pbx.contains("{VERSION}") && !pbx.contains("{CODE}"));
        let plist = get("App/Info.plist");
        assert!(
            plist.contains("<string>Notes &amp; &lt;Co&gt;</string>")
                && plist.contains("<true/>\n\t\t<key>NSAllowsLocal")
        );
        assert!(get("App/ViewController.swift").contains(SIGN));
        let page = get("App/www/index.html");
        assert!(
            page.contains(r#"<meta name="aio-server" content="">"#)
                && page.contains("<title>Notes &amp; &lt;Co&gt;</title>")
        );
        // A baked https server: App Transport Security stays strict.
        let f = files(&app(), "aio.rt.notes", 1, Some("https://notes.example.org"));
        let plist = &f.iter().find(|(n, _)| n == "App/Info.plist").unwrap().1;
        assert!(plist.contains("<key>NSAllowsArbitraryLoads</key>\n\t\t<false/>"), "{plist}");
    }

    #[test]
    fn a_standalone_project_serves_the_bundled_web_build_on_loopback() {
        let f = standalone_files(&app(), "aio.rt.notes", 1);
        let get = |p: &str| f.iter().find(|(n, _)| n == p).map(|(_, t)| t.as_str());
        let vc = get("App/ViewController.swift").unwrap();
        assert!(vc.starts_with(SIGN) && vc.contains("final class LocalServer") && vc.contains("127.0.0.1"));
        assert!(vc.contains("application/wasm") && vc.contains("www"));
        assert!(get("App/www/index.html").is_none(), "the web build fills www, not the connect form");
        let plist = get("App/Info.plist").unwrap();
        assert!(plist.contains("<key>NSAllowsLocalNetworking</key>\n\t\t<true/>"));
    }

    #[test]
    fn the_version_xcode_shows_is_its_numbers_only() {
        assert_eq!(marketing("1.2.3-beta.4"), "1.2.3");
        assert_eq!(marketing("0.1.0+git.9f3ac2b1"), "0.1.0");
        assert_eq!(marketing("2.5"), "2.5");
        assert_eq!(marketing("1.2.3.4"), "1.2.3");
        assert_eq!(marketing("dev"), "0");
    }

    /// On a Mac, the Swift is type-checked against UIKit and WebKit as Mac
    /// Catalyst has them (in the Command Line Tools' SDK: no Xcode needed).
    #[cfg(target_os = "macos")]
    #[test]
    fn the_swift_sources_typecheck_against_uikit_and_webkit() {
        let d = tempfile::tempdir().unwrap();
        let swift: Vec<PathBuf> = files(&app(), "aio.rt.notes", 1, None)
            .into_iter()
            .filter(|(n, _)| n.ends_with(".swift"))
            .map(|(n, t)| {
                let p = d.path().join(n.rsplit('/').next().unwrap());
                std::fs::write(&p, t).unwrap();
                p
            })
            .collect();
        let sdk = std::process::Command::new("xcrun").arg("--show-sdk-path").output().unwrap();
        let sdk = PathBuf::from(String::from_utf8(sdk.stdout).unwrap().trim());
        let ios = sdk.join("System/iOSSupport");
        let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };
        let o = std::process::Command::new("swiftc")
            .args(["-typecheck", "-target", &format!("{arch}-apple-ios15.4-macabi"), "-sdk"])
            .arg(&sdk)
            .arg("-Fsystem")
            .arg(ios.join("System/Library/Frameworks"))
            .arg("-I")
            .arg(ios.join("usr/lib/swift"))
            .args(&swift)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
}
