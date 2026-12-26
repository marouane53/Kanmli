import Cocoa

/// The candidate window at the caret: Arabic candidates right-aligned (RTL), the highlighted one on an
/// accent background, the Latin as typed underneath, and the active dialect in the footer.
/// A custom panel instead of IMKCandidates, for full control of RTL layout and selection.
final class CandidatePanel: NSPanel {
    static let shared = CandidatePanel()

    /// Called with the index (into the full candidate list) of a clicked row.
    var onPick: ((Int) -> Void)?

    private let view = CandidateView()
    private var hideTimer: Timer?

    private init() {
        super.init(contentRect: NSRect(x: 0, y: 0, width: 200, height: 100),
                   styleMask: [.nonactivatingPanel, .borderless],
                   backing: .buffered, defer: true)
        level = .popUpMenu
        isOpaque = false
        backgroundColor = .clear
        hasShadow = true
        hidesOnDeactivate = false
        becomesKeyOnlyIfNeeded = true
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        contentView = view
        view.onPick = { [weak self] i in self?.onPick?(i) }
    }

    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }

    /// Show `list` with `selected` highlighted under `caret` (screen coordinates, the line's rectangle).
    func show(list: CandidateList, selected: Int, expanded: Bool, dialect: Dialect, caret: NSRect) {
        hideTimer?.invalidate()
        appearance = NSAppearance(named: Settings.theme == .dark ? .darkAqua : .aqua)
        view.dark = Settings.theme == .dark
        view.update(list: list, selected: selected, expanded: expanded, dialect: dialect, toast: nil)
        place(size: view.fittingSize, caret: caret)
        orderFront(nil)
    }

    /// A short message (dialect switched) shown for a moment at the caret.
    func toast(_ text: String, dialect: Dialect, caret: NSRect) {
        appearance = NSAppearance(named: Settings.theme == .dark ? .darkAqua : .aqua)
        view.dark = Settings.theme == .dark
        view.update(list: CandidateList(), selected: 0, expanded: false, dialect: dialect, toast: text)
        place(size: view.fittingSize, caret: caret)
        orderFront(nil)
        hideTimer?.invalidate()
        hideTimer = Timer.scheduledTimer(withTimeInterval: 1.3, repeats: false) { [weak self] _ in
            self?.orderOut(nil)
        }
    }

    func hide() {
        hideTimer?.invalidate()
        orderOut(nil)
    }

    private func place(size: NSSize, caret: NSRect) {
        var origin = NSPoint(x: caret.minX, y: caret.minY - size.height - 4)
        let screen = NSScreen.screens.first { NSMouseInRect(caret.origin, $0.frame, false) } ?? NSScreen.main
        if let f = screen?.visibleFrame {
            if origin.y < f.minY { origin.y = caret.maxY + 4 }   // no room below: above the line
            if origin.x + size.width > f.maxX { origin.x = f.maxX - size.width }
            origin.x = max(origin.x, f.minX)
            origin.y = min(origin.y, f.maxY - size.height)
        }
        setFrame(NSRect(origin: origin, size: size), display: true)
        view.frame = NSRect(origin: .zero, size: size)
        view.needsDisplay = true
    }
}

private final class CandidateView: NSView {
    var onPick: ((Int) -> Void)?
    var dark = false

    private struct Row {
        let text: String
        let label: String
        let index: Int   // index into the full list
    }

    private var rows: [Row] = []
    private var selected = 0
    private var rawSelected = false
    private var latin = ""
    private var footer = ""
    private var more = false
    private var toastText: String?

    private let arabicFont = NSFont.systemFont(ofSize: 21)
    private let labelFont = NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .regular)
    private let smallFont = NSFont.systemFont(ofSize: 11)
    private let rowHeight: CGFloat = 32
    private let pad: CGFloat = 8

    override var isFlipped: Bool { true }

    func update(list: CandidateList, selected: Int, expanded: Bool, dialect: Dialect, toast: String?) {
        toastText = toast
        let choices = list.choiceIndices
        rawSelected = list.items.indices.contains(selected) && list.items[selected].isRawLatin
        let shown = expanded ? choices : Array(choices.prefix(Settings.collapsedCount))
        rows = shown.enumerated().map { (pos, e) in
            Row(text: list.items[e].t, label: pos < 9 ? "⌥\(pos + 1)" : "", index: e)
        }
        more = !expanded && choices.count > shown.count
        self.selected = selected
        latin = list.raw
        footer = dialect.footer(code: list.dialect)
    }

    private var colors: (bg: NSColor, border: NSColor, text: NSColor, dim: NSColor, hl: NSColor, hlText: NSColor) {
        dark
            ? (NSColor(white: 0.16, alpha: 0.98), NSColor(white: 1, alpha: 0.15), .white,
               NSColor(white: 0.65, alpha: 1), NSColor.systemBlue, .white)
            : (NSColor(white: 1, alpha: 0.99), NSColor(white: 0, alpha: 0.15), NSColor(white: 0.08, alpha: 1),
               NSColor(white: 0.45, alpha: 1), NSColor.systemBlue, .white)
    }

    private func width(_ s: String, _ f: NSFont) -> CGFloat {
        ceil((s as NSString).size(withAttributes: [.font: f]).width)
    }

    override var fittingSize: NSSize {
        if let t = toastText {
            return NSSize(width: width(t, NSFont.systemFont(ofSize: 15)) + 2 * pad + 8, height: 34)
        }
        let textW = rows.map { width($0.text, arabicFont) }.max() ?? 0
        let w = max(170, textW + 36 + 3 * pad, width(latin, smallFont) + 70, width(footer, smallFont) + 70)
        let h = CGFloat(rows.count) * rowHeight + 2 * 20 + pad
        return NSSize(width: ceil(w), height: ceil(h))
    }

    override func draw(_ dirtyRect: NSRect) {
        let c = colors
        let box = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 8, yRadius: 8)
        c.bg.setFill(); box.fill()
        c.border.setStroke(); box.lineWidth = 1; box.stroke()

        if let t = toastText {
            let p = NSMutableParagraphStyle(); p.alignment = .center
            (t as NSString).draw(in: bounds.insetBy(dx: pad, dy: 7),
                                 withAttributes: [.font: NSFont.systemFont(ofSize: 15), .foregroundColor: c.text, .paragraphStyle: p])
            return
        }

        let rtl = NSMutableParagraphStyle()
        rtl.alignment = .right
        rtl.baseWritingDirection = .rightToLeft
        let ltr = NSMutableParagraphStyle()
        ltr.alignment = .left
        ltr.baseWritingDirection = .leftToRight

        var y = pad / 2
        for (pos, row) in rows.enumerated() {
            let r = NSRect(x: 4, y: y, width: bounds.width - 8, height: rowHeight)
            let isSel = row.index == selected
            if isSel {
                c.hl.setFill()
                NSBezierPath(roundedRect: r, xRadius: 5, yRadius: 5).fill()
            }
            let fg = isSel ? c.hlText : c.text
            // Number hint on the right edge (the start of an RTL line), word to its left.
            let labelRect = NSRect(x: r.maxX - 28, y: r.minY + 9, width: 24, height: 16)
            (row.label as NSString).draw(in: labelRect, withAttributes: [
                .font: labelFont, .foregroundColor: isSel ? c.hlText.withAlphaComponent(0.8) : c.dim, .paragraphStyle: rtl])
            let textRect = NSRect(x: r.minX + pad, y: r.minY + 2, width: r.width - 36 - pad, height: rowHeight - 2)
            (row.text as NSString).draw(in: textRect, withAttributes: [
                .font: arabicFont, .foregroundColor: fg, .paragraphStyle: rtl])
            _ = pos
            y += rowHeight
        }

        // Footer: the Latin as typed (Esc / Shift+Space keep it) and the dialect.
        let footY = y + 4
        let latinLine = latin.isEmpty ? "" : (rawSelected ? "✓  " : "") + "\(latin)  ⎋"
        (latinLine as NSString).draw(in: NSRect(x: pad + 2, y: footY, width: bounds.width / 2, height: 16),
                                     withAttributes: [.font: smallFont, .foregroundColor: c.dim, .paragraphStyle: ltr])
        let right = more ? "▾  \(footer)" : footer
        (right as NSString).draw(in: NSRect(x: bounds.width / 2 - pad, y: footY, width: bounds.width / 2, height: 16),
                                 withAttributes: [.font: smallFont, .foregroundColor: c.dim, .paragraphStyle: rtl])
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with event: NSEvent) {
        let p = convert(event.locationInWindow, from: nil)
        let i = Int((p.y - pad / 2) / rowHeight)
        if i >= 0, i < rows.count { onPick?(rows[i].index) }
    }
}
