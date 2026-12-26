// What one metric shows: its names, color, current value and the line under the popup title.
import QtQuick
import "Format.js" as Format
import "Colors.js" as Colors

QtObject {
    id: root

    required property var collector
    property string metric: "cpu"
    // kounter (the metric's own color), accent or custom.
    property string colorMode: "kounter"
    property string customColor: ""
    // GPU: count the video encoder in the load.
    property bool countEncoder: true
    // The theme's text and accent colors. Kirigami's theme follows the color scheme only on
    // visual items, so the widget passes them in.
    property color textColor: "#E9EBEE"
    property color accentColor: "#3DAEE9"

    readonly property var s: collector.summary
    readonly property bool hasGpu: s.gpu !== undefined
    // There is something to show: the collector answers, and has this metric.
    readonly property bool available: collector.running && (metric !== "gpu" || hasGpu)

    readonly property string title: ({ cpu: i18n("CPU"), memory: i18n("Memory"), gpu: i18n("GPU"), network: i18n("Network") })[metric] || ""
    readonly property string shortLabel: ({ cpu: i18nc("short for CPU, in a panel", "CPU"), memory: i18nc("short for memory, in a panel", "MEM"), gpu: i18nc("short for GPU, in a panel", "GPU"), network: i18nc("short for network, in a panel", "NET") })[metric] || ""

    readonly property color color: {
        if (colorMode === "accent") {
            return accentColor;
        }
        if (colorMode === "custom" && customColor !== "") {
            return customColor;
        }
        return Colors.metricColor(metric, textColor);
    }

    // Past these, the panel view turns red: the only time it raises its voice.
    readonly property bool alarm: {
        if (!available) {
            return false;
        }
        switch (metric) {
        case "cpu":
            return (s.cpu || 0) >= 90;
        case "memory":
            return fraction >= 0.9;
        case "gpu":
            return (s.gpu_temp || 0) >= 85;
        default:
            return false;
        }
    }
    readonly property color alarmColor: "#FF6B6B"
    // The color the panel view draws in now.
    readonly property color liveColor: alarm ? alarmColor : color

    // CPU: the temperature, from 0 to 100 °C.
    readonly property real cpuTempFraction: available ? (s.cpu_temp || 0) / 100 : 0
    // Assumed while the collector is away, so the panel keeps its width.
    readonly property bool hasCpuTemp: !available || s.cpu_temp !== undefined
    // The temperature bar keeps the metric's color until 90 °C, whatever the load.
    readonly property color cpuTempColor: available && (s.cpu_temp || 0) >= 90 ? alarmColor : color

    // GPU: share of video memory in use.
    readonly property real vramFraction: available && s.gpu_mem_total ? s.gpu_mem_used / s.gpu_mem_total : 0
    // Network: full is the fastest the collector has seen on this machine, so a full bar
    // means "as fast as this connection goes". On a log scale from 1 KiB/s, so browsing and
    // a call show too, not only a download near the top speed. A collector too old to say
    // counts 1 MB/s.
    function rateFraction(bytesPerSec, peak) {
        const floor = 1024;
        const top = Math.max(peak || 1e6, floor * 10);
        const v = bytesPerSec || 0;
        if (v <= floor) {
            return 0;
        }
        return Math.min(Math.log(v / floor) / Math.log(top / floor), 1);
    }
    readonly property real downFraction: available ? rateFraction(s.net_down, s.net_peak_down) : 0
    readonly property real upFraction: available ? rateFraction(s.net_up, s.net_peak_up) : 0

    // Memory: share of swap in use, 0 when there is no swap.
    readonly property real swapFraction: available && s.swap_total ? s.swap_used / s.swap_total : 0
    readonly property bool hasSwap: available && (s.swap_total || 0) > 0

    // 0 to 1, for bars and rings; network has none. The GPU counts its video encoder too,
    // which can be busy while the 3D load sits near zero (recording, streaming).
    readonly property real fraction: {
        if (!available) {
            return 0;
        }
        switch (metric) {
        case "cpu":
            return (s.cpu || 0) / 100;
        case "memory":
            return s.mem_total ? s.mem_used / s.mem_total : 0;
        case "gpu":
            return Math.max(s.gpu || 0, countEncoder ? s.gpu_encoder || 0 : 0) / 100;
        default:
            return 0;
        }
    }

    // The number in the panel.
    readonly property string value: {
        if (!available) {
            return "—";
        }
        switch (metric) {
        case "cpu":
            return Format.percent(s.cpu);
        case "memory":
            return Format.percent(fraction * 100);
        case "gpu":
            // As the bar counts it, so the two agree while recording.
            return Format.percent(fraction * 100);
        default: {
            const p = Format.rateParts(s.net_down);
            return "↓" + p[0] + " " + p[1];
        }
        }
    }

    // Next to the number where there is room: GPU temperature.
    readonly property string extra: available && metric === "gpu" && s.gpu_temp !== undefined ? s.gpu_temp.toFixed(0) + "°" : ""

    // Network in the panel: both directions in one unit.
    readonly property var ratePair: Format.ratePair(s.net_down, s.net_up)

    // The popup's headline number.
    readonly property string headline: {
        if (!available) {
            return "—";
        }
        if (metric === "memory") {
            return Format.bytes(s.mem_used);
        }
        if (metric === "network") {
            return Format.rate(s.net_down);
        }
        return value;
    }

    readonly property string subtitle: {
        if (!collector.running) {
            return collector.everReplied ? i18n("The Kounter collector stopped answering") : i18n("The Kounter collector isn't running");
        }
        if (metric === "gpu" && !hasGpu) {
            return i18n("No GPU the collector can read");
        }
        const parts = [];
        switch (metric) {
        case "cpu":
            if (s.cpu_model) {
                parts.push(Format.cpuModel(s.cpu_model));
            }
            if (s.cpu_freq_max_mhz) {
                parts.push((s.cpu_freq_max_mhz / 1000).toFixed(2) + " GHz");
            }
            if (s.cpu_temp !== undefined) {
                parts.push(s.cpu_temp.toFixed(0) + " °C");
            }
            break;
        case "memory":
            parts.push(i18n("of %1", Format.bytes(s.mem_total)));
            if (s.swap_total) {
                parts.push(i18n("swap %1", Format.bytes(s.swap_used)));
            }
            break;
        case "gpu":
            parts.push(Format.gpuModel(s.gpu_name));
            if (s.gpu_temp !== undefined) {
                parts.push(s.gpu_temp.toFixed(0) + " °C");
            }
            if (s.gpu_power !== undefined) {
                parts.push(s.gpu_power.toFixed(0) + " W");
            }
            if (s.gpu_mem_used !== undefined) {
                parts.push(i18n("VRAM %1 / %2", Format.bytes(s.gpu_mem_used), Format.bytes(s.gpu_mem_total)));
            }
            break;
        default:
            parts.push(i18n("↑ %1", Format.rate(s.net_up)));
            break;
        }
        return parts.join(" · ");
    }
}
