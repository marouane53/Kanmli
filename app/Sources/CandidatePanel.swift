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
    private var lastDark: Bool?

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
        hideTimer?.invalidate(); hideTimer = nil
        let dark = Settings.theme == .dark
        if lastDark != dark {
            appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
            view.dark = dark
            lastDark = dark
        }
        view.update(list: list, selected: selected, expanded: expanded, dialect: dialect, toast: nil)
        place(size: view.fittingSize, caret: caret)
        orderFront(nil)
    }

    /// A short message (dialect switched) shown for a moment at the caret.
    func toast(_ text: String, dialect: Dialect, caret: NSRect) {
        let dark = Settings.theme == .dark
        if lastDark != dark {
            appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
            view.dark = dark
            lastDark = dark
        }
        view.update(list: CandidateList(), selected: 0, expanded: false, dialect: dialect, toast: text)
        place(size: view.fittingSize, caret: caret)
        orderFront(nil)
        hideTimer?.invalidate()
        hideTimer = Timer.scheduledTimer(withTimeInterval: 1.3, repeats: false) { [weak self] _ in
            self?.hideTimer = nil
            self?.orderOut(nil)
        }
    }

    func hide() {
        hideTimer?.invalidate(); hideTimer = nil
        orderOut(nil)
    }

    private func place(size: NSSize, caret: NSRect) {
        var origin = NSPoint(x: caret.minX, y: caret.minY - size.height - 4)
        let screen = NSScreen.screens.first { $0.frame.contains(caret.origin) }
            ?? NSScreen.screens.first { $0.frame.intersects(caret) }
            ?? NSScreen.main
        if let f = screen?.visibleFrame {
            if origin.y < f.minY { origin.y = caret.maxY + 4 }   // no room below: above the line
            if origin.x + size.width > f.maxX { origin.x = f.maxX - size.width }
            origin.x = max(origin.x, f.minX)
            origin.y = min(origin.y, f.maxY - size.height)
        }
        setFrame(NSRect(origin: origin, size: size), display: false)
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
    private var cachedSize = NSSize(width: 170, height: 80)

    private let arabicFont = NSFont.systemFont(ofSize: 21)
    private let labelFont = NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .regular)
    private let smallFont = NSFont.systemFont(ofSize: 11)
    private let toastFont = NSFont.systemFont(ofSize: 15)
    private let rowHeight: CGFloat = 32
    private let pad: CGFloat = 8
    private static let darkColors = (
        bg: NSColor(white: 0.16, alpha: 0.98), border: NSColor(white: 1, alpha: 0.15),
        text: NSColor.white, dim: NSColor(white: 0.72, alpha: 1),
        hl: NSColor(srgbRed: 0.05, green: 0.36, blue: 0.82, alpha: 1), hlText: NSColor.white
    )
    private static let lightColors = (
        bg: NSColor(white: 1, alpha: 0.99), border: NSColor(white: 0, alpha: 0.15),
        text: NSColor(white: 0.08, alpha: 1), dim: NSColor(white: 0.38, alpha: 1),
        hl: NSColor(srgbRed: 0.05, green: 0.36, blue: 0.82, alpha: 1), hlText: NSColor.white
    )
    private static let rtlStyle: NSParagraphStyle = {
        let p = NSMutableParagraphStyle()
        p.alignment = .right
        p.baseWritingDirection = .rightToLeft
        return p
    }()
    private static let labelStyle: NSParagraphStyle = {
        let p = NSMutableParagraphStyle()
        p.alignment = .right
        p.baseWritingDirection = .leftToRight
        return p
    }()
    private static let ltrStyle: NSParagraphStyle = {
        let p = NSMutableParagraphStyle()
        p.alignment = .left
        p.baseWritingDirection = .leftToRight
        p.lineBreakMode = .byTruncatingTail
        return p
    }()
    private static let centerStyle: NSParagraphStyle = {
        let p = NSMutableParagraphStyle()
        p.alignment = .center
        return p
    }()

    override var isFlipped: Bool { true }

    func update(list: CandidateList, selected: Int, expanded: Bool, dialect: Dialect, toast: String?) {
        toastText = toast
        let choices = list.items.enumerated().filter { !$0.element.isRawLatin }
        let shown = expanded ? choices : Array(choices.prefix(Settings.collapsedCount))
        rows = shown.enumerated().map { (pos, e) in
            Row(text: e.element.t, label: pos < 9 ? "⌥\(pos + 1)" : "", index: e.offset)
        }
        more = !expanded && choices.count > shown.count
        self.selected = selected
        rawSelected = list.rawIndex == selected
        latin = list.raw
        footer = dialect.footer(code: list.dialect)
        if let t = toast {
            cachedSize = NSSize(width: width(t, toastFont) + 2 * pad + 8, height: 34)
        } else {
            let textW = rows.map { width($0.text, arabicFont) }.max() ?? 0
            let leftText = latin.isEmpty ? "" : "\(latin)  ⎋"
            let rightText = more ? "▾  \(footer)" : footer
            let footW = width(leftText, smallFont) + width(rightText, smallFont) + 3 * pad + 16
            let w = max(170, textW + 36 + 3 * pad, footW)
            let h = CGFloat(rows.count) * rowHeight + 2 * 20 + pad
            cachedSize = NSSize(width: ceil(w), height: ceil(h))
        }
    }

    private func width(_ s: String, _ f: NSFont) -> CGFloat {
        ceil((s as NSString).size(withAttributes: [.font: f]).width)
    }

    override var fittingSize: NSSize { cachedSize }

    override func draw(_ dirtyRect: NSRect) {
        let c = dark ? Self.darkColors : Self.lightColors
        let box = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 8, yRadius: 8)
        c.bg.setFill(); box.fill()
        c.border.setStroke(); box.lineWidth = 1; box.stroke()

        if let t = toastText {
            (t as NSString).draw(in: bounds.insetBy(dx: pad, dy: 7),
                                 withAttributes: [.font: toastFont, .foregroundColor: c.text, .paragraphStyle: Self.centerStyle])
            return
        }

        var y = pad / 2
        for row in rows {
            let r = NSRect(x: 4, y: y, width: bounds.width - 8, height: rowHeight)
            let isSel = row.index == selected
            if isSel {
                c.hl.setFill()
                NSBezierPath(roundedRect: r, xRadius: 5, yRadius: 5).fill()
            }
            let fg = isSel ? c.hlText : c.text
            // Number hint on the right edge (drawn LTR so ⌥1 never flips to 1⌥).
            let labelRect = NSRect(x: r.maxX - 30, y: r.minY + 9, width: 26, height: 16)
            (row.label as NSString).draw(in: labelRect, withAttributes: [
                .font: labelFont, .foregroundColor: isSel ? c.hlText : c.dim, .paragraphStyle: Self.labelStyle])
            let textRect = NSRect(x: r.minX + pad, y: r.minY + 2, width: r.width - 38 - pad, height: rowHeight - 2)
            (row.text as NSString).draw(in: textRect, withAttributes: [
                .font: arabicFont, .foregroundColor: fg, .paragraphStyle: Self.rtlStyle])
            y += rowHeight
        }

        // Footer: non-overlapping left (Latin + Esc) and right (dialect) halves.
        let footY = y + 4
        let latinLine = latin.isEmpty ? "" : "\(latin)  ⎋"
        let right = more ? "▾  \(footer)" : footer
        let rightW = width(right, smallFont) + 4
        let rightX = max(pad + 2, bounds.width - pad - rightW)
        let leftW = max(0, rightX - (pad + 2) - 8)
        let leftRect = NSRect(x: pad + 2, y: footY, width: leftW, height: 16)
        if rawSelected && !latinLine.isEmpty {
            c.hl.setFill()
            NSBezierPath(roundedRect: leftRect.insetBy(dx: -3, dy: -1), xRadius: 4, yRadius: 4).fill()
        }
        (latinLine as NSString).draw(in: leftRect, withAttributes: [
            .font: smallFont, .foregroundColor: rawSelected ? c.hlText : c.dim, .paragraphStyle: Self.ltrStyle])
        (right as NSString).draw(in: NSRect(x: rightX, y: footY, width: rightW, height: 16),
                                 withAttributes: [.font: smallFont, .foregroundColor: c.dim, .paragraphStyle: Self.rtlStyle])
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with event: NSEvent) {
        let p = convert(event.locationInWindow, from: nil)
        guard p.x >= 4, p.x <= bounds.width - 4, p.y >= pad / 2 else { return }
        let i = Int(floor((p.y - pad / 2) / rowHeight))
        if i >= 0, i < rows.count { onPick?(rows[i].index) }
    }
}
