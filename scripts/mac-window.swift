// Uses the open Sidestone as a person with a mouse would, for scripts/check-window.sh. It finds things by their
// names for a screen reader, so it also notices when those are gone.
//   list               every text on the screen, with its place
//   press "name"       clicks a button
//   play E5            clicks a point of the 9x9 board
//   fits               whether the window lies on the screen
import Cocoa
let a = CommandLine.arguments
guard let app = NSWorkspace.shared.runningApplications.first(where: { $0.bundleIdentifier == "io.github.uncrayon.sidestone" }) else { print("not running"); exit(2) }
guard AXIsProcessTrusted() else { print("this program may not use the accessibility tree"); exit(2) }
app.activate(options: [.activateIgnoringOtherApps])
let root = AXUIElementCreateApplication(app.processIdentifier)
AXUIElementSetAttributeValue(root, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue)
AXUIElementSetAttributeValue(root, "AXManualAccessibility" as CFString, kCFBooleanTrue)
func get(_ e: AXUIElement, _ n: String) -> CFTypeRef? { var v: CFTypeRef?; return AXUIElementCopyAttributeValue(e, n as CFString, &v) == .success ? v : nil }
func text(_ e: AXUIElement) -> String { [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute].compactMap { get(e, $0) as? String }.filter { !$0.isEmpty }.joined(separator: " | ") }
func frame(_ e: AXUIElement) -> CGRect {
  var p = CGPoint.zero, s = CGSize.zero
  if let v = get(e, kAXPositionAttribute) { AXValueGetValue(v as! AXValue, .cgPoint, &p) }
  if let v = get(e, kAXSizeAttribute) { AXValueGetValue(v as! AXValue, .cgSize, &s) }
  return CGRect(origin: p, size: s)
}
var all: [(AXUIElement, String, String)] = []
func walk(_ e: AXUIElement, _ d: Int) {
  if d > 60 || all.count > 4000 { return }
  all.append((e, get(e, kAXRoleAttribute) as? String ?? "?", text(e)))
  for c in (get(e, kAXChildrenAttribute) as? [AXUIElement]) ?? [] { walk(c, d + 1) }
}
func click(_ at: CGPoint) {
  for t in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] { CGEvent(mouseEventSource: nil, mouseType: t, mouseCursorPosition: at, mouseButton: .left)?.post(tap: .cghidEventTap); usleep(80000) }
}
// WebKit builds its tree only once somebody asks.
for _ in 0..<10 { all = []; walk(root, 0); if all.count > 40 { break }; usleep(500000) }
switch a.count > 1 ? a[1] : "list" {
case "press":
  let hits = all.filter { ["AXButton", "AXRadioButton", "AXCheckBox"].contains($0.1) }
  guard let hit = hits.first(where: { $0.2 == a[2] }) ?? hits.first(where: { $0.2.contains(a[2]) }) else { print("no button \(a[2])"); exit(1) }
  let f = frame(hit.0); print("press \(hit.2)"); click(CGPoint(x: f.midX, y: f.midY))
case "play":
  guard let hit = all.first(where: { $0.2.hasPrefix("Board, 9×9") }) else { print("no board"); exit(1) }
  // The columns have no I. The lines start 9.6% from the edge of the wood.
  let f = frame(hit.0), step = 0.101, edge = 0.096
  let x = Double("ABCDEFGHJ".firstIndex(of: a[2].first!)!.utf16Offset(in: "ABCDEFGHJ")), y = 9 - Double(a[2].dropFirst())!
  print("play \(a[2])"); click(CGPoint(x: f.minX + f.width * (edge + x * step), y: f.minY + f.height * (edge + y * step)))
case "fits":
  guard let window = all.first(where: { $0.1 == "AXWindow" }), let screen = NSScreen.main else { print("no window"); exit(1) }
  let f = frame(window.0); print("window \(f), screen \(screen.frame.size)")
  exit(f.minX >= 0 && f.minY >= 0 && f.maxX <= screen.frame.width && f.maxY <= screen.frame.height ? 0 : 1)
default:
  for (e, r, t) in all where !t.isEmpty { print(r, t.prefix(200), frame(e)) }
}
