// Polls the Kounter collector over the session bus once per collector tick. On the panel only
// `Summary()`, plus the per-thread load for CPU (and per core, for bars per core) and the
// sparklines where the view draws them; the popup adds the history and top processes while
// it is open.
import QtQuick
import org.kde.plasma.workspace.dbus as DBus

Item {
    id: root

    // cpu, memory, gpu or network.
    property string metric: "cpu"
    // The popup is open: also fetch what it shows.
    property bool detailed: false
    // The panel view draws the last minute as a line (vertical panels only).
    property bool wantSpark: true

    // A reply came from the collector at the last poll.
    property bool running: false
    property bool everReplied: false
    // The latest Summary(), unwrapped to plain values (see the keys in crates/proto).
    property var summary: ({})
    // The last minute, oldest first, a value per point.
    property var spark: []
    // Network only: upload, with `spark` the download.
    property var sparkUp: []
    // Per-thread load, for CPU.
    property var threads: []
    // Per-core load, for CPU, while the view draws a bar per core.
    property bool wantCores: false
    property var cores: []
    // Popup only.
    property var history: []
    // [{ name, value }], busiest first, for the metric (not for network).
    property var topProcesses: []

    property int sparkPoints: 30

    readonly property string sparkMetric: ({ cpu: "cpu", memory: "mem", gpu: "gpu", network: "net_down" })[metric] || "cpu"
    readonly property string sortKey: ({ cpu: "cpu", memory: "memory", gpu: "gpu" })[metric] || ""

    signal polled()

    // Replies come as {value: …} wrappers, nested for containers; strip them.
    function unwrap(v) {
        if (v === null || typeof v !== "object") {
            return v;
        }
        // Lists arrive as array-like sequences, not JS arrays.
        if (Array.isArray(v) || typeof v.length === "number") {
            return Array.from(v, unwrap);
        }
        const keys = Object.keys(v);
        if (keys.length === 1 && keys[0] === "value") {
            return unwrap(v.value);
        }
        const out = {};
        for (const k of keys) {
            out[k] = unwrap(v[k]);
        }
        return out;
    }

    function call(member, args, done, failed) {
        const msg = {
            service: "io.github.iamkaf.Kounter",
            path: "/io/github/iamkaf/Kounter",
            iface: "io.github.iamkaf.Kounter",
            member: member,
        };
        if (args) {
            msg.arguments = args;
        }
        DBus.SessionBus.asyncCall(msg, reply => done(unwrap(reply.value)), reply => {
            if (failed) {
                failed(reply);
            }
        });
    }

    function poll() {
        call("Summary", null, v => {
            root.summary = v;
            root.running = true;
            root.everReplied = true;
            root.polled();
        }, () => {
            root.running = false;
            root.summary = {};
        });
        if (wantSpark) {
            const points = new DBus.uint32(sparkPoints);
            call("Sparkline", [new DBus.string(sparkMetric), points], v => root.spark = v, () => root.spark = []);
            if (metric === "network") {
                call("Sparkline", [new DBus.string("net_up"), points], v => root.sparkUp = v, () => root.sparkUp = []);
            }
        }
        if (metric === "cpu") {
            call("PerThreadLoad", null, v => root.threads = v, () => root.threads = []);
            if (wantCores) {
                // A collector older than 0.2 doesn't have it: the view falls back to threads.
                call("PerCoreLoad", null, v => root.cores = v, () => root.cores = []);
            }
        }
        if (!detailed) {
            return;
        }
        call("History", [new DBus.string(sparkMetric), new DBus.uint32(60)], v => root.history = v, () => root.history = []);
        if (sortKey !== "") {
            // Fields of a process row, in order: pid, ppid, uid, name, state, cpu, memory,
            // gpu, disk, threads, app.
            const field = ({ cpu: 5, memory: 6, gpu: 7 })[metric];
            call("Processes", [new DBus.string(sortKey), new DBus.string(""), new DBus.uint32(3)], rows => {
                root.topProcesses = rows
                    .filter(r => metric !== "gpu" || r[7] >= 0)
                    .map(r => ({ name: r[3], value: r[field] }));
            });
        }
    }

    // Raise the app, or start it.
    function showApp() {
        call("ShowApp", null, () => {});
    }

    onDetailedChanged: {
        if (detailed) {
            poll();
        }
    }
    onMetricChanged: poll()

    Timer {
        interval: Math.max(250, root.summary.tick_ms || 1000)
        running: true
        repeat: true
        triggeredOnStart: true
        onTriggered: root.poll()
    }
}
