// SPDX-License-Identifier: AGPL-3.0-or-later

// The core from C#: start the proxy, receive an event, send a repeater
// request, as the Windows app will (ADR 0008). The same steps as
// apple/Tests/HiccupTests/SmokeTests.swift.
using System.Text;
using System.Threading.Channels;
using uniffi.hiccup_control;
using uniffi.hiccup_ffi;

static void Check(bool ok, string what) { if (!ok) throw new Exception("failed: " + what); }

var dir = Directory.CreateTempSubdirectory("hiccup-cs-").FullName;
try {
    var hiccup = new Hiccup("cs-smoke", dir, Path.Combine(dir, "smoke.hiccup"));
    var events = new Events();
    var subscription = hiccup.Subscribe(events);

    var p = new ProxyStartParams(Listen: new[] { "127.0.0.1:0" });
    Check(p.VerifyUpstream, "certificates verified by default");
    var started = await hiccup.ProxyStart(p);
    var address = started.Proxy.Listen[0];
    var port = ushort.Parse(address.Split(':').Last());
    Console.WriteLine($"proxy on {address}");

    var first = await events.Channel.Reader.ReadAsync().AsTask().WaitAsync(TimeSpan.FromSeconds(10));
    Check(first is Event.ProxyState { Event.Running: true }, "proxy.state first, running");

    var request = Encoding.ASCII.GetBytes("GET /smoke HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    var tab = await hiccup.RepeaterNew(new RepeaterNewParams(
        Target: new RepeaterTarget("127.0.0.1", port, false), Request: request));
    Check(tab.Request!.SequenceEqual(request), "tab keeps the bytes");
    var sent = await hiccup.RepeaterSend(tab.Id);
    var send = sent.Sends[0];
    Check(send.Request.SequenceEqual(request), "the bytes, exactly");
    Check(send.Summary.Status == 400, "Hiccup's 400");
    Console.WriteLine(Encoding.ASCII.GetString(send.Response).Split("\r\n")[0]);

    try {
        await hiccup.RepeaterShow(999);
        Check(false, "no tab 999");
    } catch (HiccupException.Failed e) {
        Check(e.code == -32602 && e.message.Contains("no repeater tab"), "typed error");
    }

    subscription.Cancel();
    await hiccup.Close();
    subscription.Dispose();
    hiccup.Dispose();
    Console.WriteLine("C# smoke test passed");
} finally {
    Directory.Delete(dir, true);
}

class Events : EventListener {
    public readonly Channel<Event> Channel = System.Threading.Channels.Channel.CreateUnbounded<Event>();
    // Called on the core's threads: the app moves events to the UI thread.
    public void OnEvent(Event @event) => Channel.Writer.TryWrite(@event);
}
