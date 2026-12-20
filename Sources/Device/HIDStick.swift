// The AB6's USB HID side: input report 0x01 (8 axes, a hat, 128 buttons) read on a thread of its own at
// the base's ~1000 Hz, and output/feature reports for force feedback (see ForceFeedback.swift).

import Foundation
import IOKit.hid

/// One reading of the stick, as the base reports it.
struct StickState: Equatable, Sendable {
    /// X, Y, Z, Rx, Ry, Rz, Slider, Dial: 0…65535, 32767 is centre for a centred axis.
    var axes = [UInt16](repeating: 0, count: 8)
    /// 0…7 clockwise from up; nil when centred.
    var hat: Int?
    /// 128 buttons, bit n = button n+1.
    var buttons: (UInt64, UInt64) = (0, 0)

    func isPressed(_ n: Int) -> Bool {
        n < 64 ? buttons.0 & (1 << UInt64(n)) != 0 : buttons.1 & (1 << UInt64(n - 64)) != 0
    }

    var pressed: [Int] { (0..<128).filter(isPressed) }

    /// -1…1 around centre.
    func normalized(_ axis: Int) -> Double { (Double(axes[axis]) - 32767.5) / 32767.5 }

    static func == (a: StickState, b: StickState) -> Bool {
        a.axes == b.axes && a.hat == b.hat && a.buttons == b.buttons
    }
}

enum AxisID: Int, CaseIterable, Identifiable {
    case x, y, z, rx, ry, rz, slider, dial
    var id: Int { rawValue }
    var usageName: String { ["X", "Y", "Z", "Rx", "Ry", "Rz", "Slider", "Dial"][rawValue] }
}

final class HIDStick: @unchecked Sendable {
    static let vendorID = 0x346E
    static let productIDs: Set<Int> = [0x1002, 0x1000] // AB6, AB9

    private let lock = NSLock()
    private var _state = StickState()
    private var _connected = false
    private var _product = ""
    private var _reportCount = 0
    private var device: IOHIDDevice?
    private var manager: IOHIDManager?
    private var thread: Thread?
    private var runLoop: CFRunLoop?
    private let reportBuffer = UnsafeMutablePointer<UInt8>.allocate(capacity: 64)

    /// Called on the HID thread for every report that changes the state. Keep it short.
    var onChange: (@Sendable (StickState) -> Void)?
    /// Called on the HID thread when the base appears or goes.
    var onConnection: (@Sendable (Bool) -> Void)?

    var state: StickState { lock.withLock { _state } }
    var isConnected: Bool { lock.withLock { _connected } }
    var productName: String { lock.withLock { _product } }
    /// Reports received since the last call.
    func takeReportCount() -> Int { lock.withLock { defer { _reportCount = 0 }; return _reportCount } }

    func start() {
        guard thread == nil else { return }
        let t = Thread { [weak self] in self?.run() }
        t.name = "Trim HID"
        t.qualityOfService = .userInteractive
        thread = t
        t.start()
    }

    private func run() {
        runLoop = CFRunLoopGetCurrent()
        let m = IOHIDManagerCreate(kCFAllocatorDefault, IOOptionBits(kIOHIDOptionsTypeNone))
        manager = m
        IOHIDManagerSetDeviceMatching(m, [
            kIOHIDVendorIDKey: HIDStick.vendorID,
            kIOHIDPrimaryUsagePageKey: kHIDPage_GenericDesktop,
            kIOHIDPrimaryUsageKey: kHIDUsage_GD_Joystick,
        ] as CFDictionary)
        let ctx = Unmanaged.passUnretained(self).toOpaque()
        IOHIDManagerRegisterDeviceMatchingCallback(m, { ctx, _, _, dev in
            Unmanaged<HIDStick>.fromOpaque(ctx!).takeUnretainedValue().attach(dev)
        }, ctx)
        IOHIDManagerRegisterDeviceRemovalCallback(m, { ctx, _, _, dev in
            Unmanaged<HIDStick>.fromOpaque(ctx!).takeUnretainedValue().detach(dev)
        }, ctx)
        IOHIDManagerScheduleWithRunLoop(m, CFRunLoopGetCurrent(), CFRunLoopMode.defaultMode.rawValue)
        IOHIDManagerOpen(m, IOOptionBits(kIOHIDOptionsTypeNone))
        CFRunLoopRun()
    }

    private func attach(_ dev: IOHIDDevice) {
        let pid = IOHIDDeviceGetProperty(dev, kIOHIDProductIDKey as CFString) as? Int ?? 0
        guard HIDStick.productIDs.contains(pid), device == nil else { return }
        device = dev
        let name = IOHIDDeviceGetProperty(dev, kIOHIDProductKey as CFString) as? String ?? "MOZA base"
        let ctx = Unmanaged.passUnretained(self).toOpaque()
        IOHIDDeviceRegisterInputReportCallback(dev, reportBuffer, 64, { ctx, _, _, _, id, report, len in
            Unmanaged<HIDStick>.fromOpaque(ctx!).takeUnretainedValue().handle(id: id, report, len)
        }, ctx)
        lock.withLock { _connected = true; _product = name }
        onConnection?(true)
    }

    private func detach(_ dev: IOHIDDevice) {
        guard dev == device else { return }
        device = nil
        lock.withLock { _connected = false; _state = StickState() }
        onConnection?(false)
    }

    /// Report 0x01: [id] [8 × u16 axes] [hat:4 | buttons…] … The hat sits in the low nibble of byte 17 and
    /// the 128 button bits follow, starting at bit 4 of that byte.
    private func handle(id: UInt32, _ r: UnsafeMutablePointer<UInt8>, _ len: CFIndex) {
        guard id == 1, len >= 34 else { return }
        var s = StickState()
        for i in 0..<8 { s.axes[i] = UInt16(r[1 + i * 2]) | UInt16(r[2 + i * 2]) << 8 }
        let hat = Int(r[17] & 0x0F)
        s.hat = hat < 8 ? hat : nil
        // 128 bits starting at bit 4 of byte 17
        var lo: UInt64 = 0, hi: UInt64 = 0
        for b in 0..<128 {
            let bit = 4 + b
            let byte = 17 + bit / 8
            if r[byte] & (1 << UInt8(bit % 8)) != 0 {
                if b < 64 { lo |= 1 << UInt64(b) } else { hi |= 1 << UInt64(b - 64) }
            }
        }
        s.buttons = (lo, hi)
        let changed: Bool = lock.withLock {
            _reportCount += 1
            if _state == s { return false }
            _state = s
            return true
        }
        if changed { onChange?(s) }
    }

    // MARK: - reports out (force feedback)

    @discardableResult
    func setOutput(_ bytes: [UInt8]) -> IOReturn {
        guard let dev = lock.withLock({ device }) else { return kIOReturnNotAttached }
        return bytes.withUnsafeBufferPointer { IOHIDDeviceSetReport(dev, kIOHIDReportTypeOutput, CFIndex(bytes[0]), $0.baseAddress!, bytes.count) }
    }

    @discardableResult
    func setFeature(_ bytes: [UInt8]) -> IOReturn {
        guard let dev = lock.withLock({ device }) else { return kIOReturnNotAttached }
        return bytes.withUnsafeBufferPointer { IOHIDDeviceSetReport(dev, kIOHIDReportTypeFeature, CFIndex(bytes[0]), $0.baseAddress!, bytes.count) }
    }

    func getFeature(_ id: UInt8, length: Int) -> [UInt8]? {
        guard let dev = lock.withLock({ device }) else { return nil }
        var buf = [UInt8](repeating: 0, count: length)
        buf[0] = id
        var len = CFIndex(length)
        let r = buf.withUnsafeMutableBufferPointer { IOHIDDeviceGetReport(dev, kIOHIDReportTypeFeature, CFIndex(id), $0.baseAddress!, &len) }
        return r == kIOReturnSuccess ? Array(buf.prefix(len)) : nil
    }
}
