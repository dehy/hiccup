// SPDX-License-Identifier: AGPL-3.0-or-later

// The core from Swift: start the proxy, receive an event, send a repeater
// request, as the apps will.

import Foundation
import XCTest

@testable import Hiccup

/// Hands events to the test, from the core's threads.
final class Events: EventListener {
    let stream: AsyncStream<Event>
    private let continuation: AsyncStream<Event>.Continuation

    init() {
        (stream, continuation) = AsyncStream.makeStream(of: Event.self)
    }

    func onEvent(event: Event) {
        continuation.yield(event)
    }
}

final class SmokeTests: XCTestCase {
    func testProxyEventsAndRepeater() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("hiccup-swift-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let hiccup = try Hiccup(
            name: "swift-smoke",
            dataDir: dir.path,
            project: dir.appendingPathComponent("smoke.hiccup").path
        )
        let events = Events()
        let subscription = hiccup.subscribe(listener: events)
        defer { subscription.cancel() }

        // The defaults are the API's: certificates are verified.
        let params = ProxyStartParams(listen: ["127.0.0.1:0"])
        XCTAssertTrue(params.verifyUpstream)
        let started = try await hiccup.proxyStart(params: params)
        let address = try XCTUnwrap(started.proxy.listen.first)
        let port = try XCTUnwrap(UInt16(address.split(separator: ":").last ?? ""))

        // `proxy.state` arrives through the listener.
        var iterator = events.stream.makeAsyncIterator()
        guard case .proxyState(let state) = await iterator.next() else {
            return XCTFail("expected proxy.state first")
        }
        XCTAssertTrue(state.running)

        // A repeater tab, sent to the proxy itself: a request in origin-form
        // gets Hiccup's 400, read back with its exact bytes.
        let request = Data("GET /smoke HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n".utf8)
        let tab = try await hiccup.repeaterNew(
            params: RepeaterNewParams(
                target: RepeaterTarget(host: "127.0.0.1", port: port, tls: false),
                request: request
            ))
        XCTAssertEqual(tab.request, request)
        let sent = try await hiccup.repeaterSend(id: tab.id)
        let first = try XCTUnwrap(sent.sends.first)
        XCTAssertEqual(first.request, request, "the bytes, exactly")
        XCTAssertEqual(first.summary.status, 400)
        XCTAssertTrue(first.response.starts(with: Data("HTTP/1.1 400".utf8)))

        // Errors are typed.
        do {
            _ = try await hiccup.repeaterShow(id: 999)
            XCTFail("no tab 999")
        } catch HiccupError.Failed(let code, let message) {
            XCTAssertEqual(code, -32602)
            XCTAssertTrue(message.contains("no repeater tab"))
        }

        try await hiccup.close()
    }
}
