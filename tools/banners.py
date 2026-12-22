#!/usr/bin/env python3
"""Draw the README's two banners with the panel widget's own QML and made-up readings:

- `.github/banner.png`: the project banner, 1280×400.
- `.github/widgets.png`: the four panel widgets on a panel, with what each bar shows.

    tools/banners.py [out-dir]   (default: .github)

Like tools/plasmoid-preview.py, it loads the widget's views in the stock `qml` runtime,
offscreen, with the app's bundled fonts. Both come out at twice their size, for sharp
screens. The panel is drawn on its own at eight times its size first: scaling it up inside
the scene would blur its edges. Change the readings in FAKE below.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
QML = "/usr/lib64/qt6/bin/qml"
FONTS = os.path.join(REPO, "crates/app/assets/fonts")

# What the widgets show: a busy moment on a 24-thread machine.
FAKE = r'''
        property var summary: ({
            cpu: 63, cpu_threads: 24, cpu_temp: 68,
            mem_used: 37.1e9, mem_total: 64e9, swap_used: 0.35e9, swap_total: 8e9,
            gpu: 72, gpu_mem_used: 6.7e9, gpu_mem_total: 16e9, gpu_temp: 64, gpu_name: "GPU",
            net_down: 17.5e6, net_up: 1.1e6, net_peak_down: 24e6, net_peak_up: 4.2e6,
        })
        property var threads: [92, 15, 78, 64, 100, 8, 55, 71, 96, 22, 40, 88,
                               67, 12, 81, 49, 99, 30, 73, 58, 85, 19, 62, 94]
'''

SCENE = r'''
import QtQuick
import QtQuick.Layouts
import QtQuick.Window
import org.kde.kirigami as Kirigami

Window {
    id: win
    // After "--": banner|panel|widgets, the panel's PNG (made by "panel"), the output.
    readonly property var args: Qt.application.arguments
    readonly property string mode: args[args.length - 3]
    width: mode === "panel" ? panel.width : 1280
    height: mode === "panel" ? panel.height : mode === "widgets" ? 420 : 400
    visible: true
    color: "transparent"

    FontLoader { source: "file://@FONTS@/Inter-Regular.ttf" }
    FontLoader { source: "file://@FONTS@/Inter-Medium.ttf" }
    FontLoader { source: "file://@FONTS@/Inter-SemiBold.ttf" }
    FontLoader { source: "file://@FONTS@/JetBrainsMono-Regular.ttf" }
    FontLoader { source: "file://@FONTS@/JetBrainsMono-Medium.ttf" }

    readonly property color text: "#E9EBEE"
    readonly property color muted: "#A2A8B3"
    readonly property color blue: "#5CC8FF"

    component Fake: QtObject {
        property string metric
        property bool running: true
        property bool everReplied: true
@FAKE@
        property var spark: []
        property var sparkUp: []
        property int sparkPoints: 30
        property var history: []
        property var topProcesses: []
    }
    Fake { id: cpuC; metric: "cpu" }
    Fake { id: memC; metric: "memory" }
    Fake { id: gpuC; metric: "gpu" }
    Fake { id: netC; metric: "network" }
    readonly property var collectors: [cpuC, memC, gpuC, netC]
    MetricInfo { id: cpuI; collector: cpuC; metric: "cpu" }
    MetricInfo { id: memI; collector: memC; metric: "memory" }
    MetricInfo { id: gpuI; collector: gpuC; metric: "gpu" }
    MetricInfo { id: netI; collector: netC; metric: "network" }
    readonly property var infos: [cpuI, memI, gpuI, netI]

    Item {
        id: page
        anchors.fill: parent
        Kirigami.Theme.inherit: false
        Kirigami.Theme.textColor: win.text
        Kirigami.Theme.backgroundColor: "#202326"
        Kirigami.Theme.highlightColor: "#3DAEE9"

        Rectangle {
            visible: win.mode !== "panel"
            anchors.fill: parent
            color: "#0E0F12"
        }

        // A dark Breeze panel, 46 px, with widgets 30 px tall as Plasma lays them out. Drawn
        // as it is in "panel" mode; in "widgets" mode, only measured for the captions.
        Rectangle {
            id: panel
            // Not `visible: false`: layouts skip invisible items, and this one is measured.
            opacity: win.mode === "panel" ? 1 : 0
            color: "#202326"
            radius: 8
            height: 46
            width: strip.implicitWidth + 28
            RowLayout {
                id: strip
                anchors.centerIn: parent
                spacing: 12
                Repeater {
                    id: widgets
                    model: 4
                    CompactView {
                        required property int index
                        info: win.infos[index]
                        collector: win.collectors[index]
                        thickness: 30
                        Layout.preferredHeight: 30
                    }
                }
            }
        }

        // ---- the project banner ----
        Item {
            visible: win.mode === "banner"
            anchors.fill: parent

            Column {
                x: 72
                anchors.verticalCenter: parent.verticalCenter
                spacing: 0
                Text {
                    text: "Kounter"
                    color: win.text
                    font { family: "Inter"; weight: Font.DemiBold; pixelSize: 104; letterSpacing: -3 }
                }
                Text {
                    text: "A system monitor for KDE Plasma"
                    color: win.muted
                    font { family: "Inter"; weight: Font.Medium; pixelSize: 28 }
                }
                Item { width: 1; height: 30 }
                Text {
                    text: "app · panel widgets · tray"
                    color: win.muted
                    font { family: "JetBrains Mono"; pixelSize: 17 }
                }
                Item { width: 1; height: 8 }
                Text {
                    textFormat: Text.StyledText
                    text: '<font color="' + win.blue + '">1.3%</font> of a core, window open'
                    color: win.muted
                    font { family: "JetBrains Mono"; pixelSize: 17 }
                }
            }

            // The CPU widget's bars, large: Kounter's whole vocabulary.
            ThreadBars {
                anchors.right: parent.right
                anchors.rightMargin: 72
                anchors.verticalCenter: parent.verticalCenter
                values: cpuC.threads
                color: win.blue
                track: Qt.alpha(win.text, 0.08)
                barHeight: 240
                barWidth: 14
                spacing: 8
            }
        }

        // ---- the panel widgets ----
        Item {
            visible: win.mode === "widgets"
            anchors.fill: parent

            Text {
                id: heading
                x: 68
                y: 44
                text: "Panel widgets"
                color: win.text
                font { family: "Inter"; weight: Font.DemiBold; pixelSize: 34; letterSpacing: -0.5 }
            }
            Text {
                anchors.left: heading.right
                anchors.leftMargin: 16
                anchors.baseline: heading.baseline
                text: "one per metric, readable from across the room"
                color: win.muted
                font { family: "JetBrains Mono"; pixelSize: 16 }
            }

            // The panel, four times as large.
            Image {
                id: big
                x: 68
                y: 112
                width: panel.width * 4
                height: panel.height * 4
                source: win.mode === "widgets" ? "file://" + win.args[win.args.length - 2] : ""
                smooth: true
                mipmap: true
            }

            Repeater {
                id: captions
                model: [
                    ["CPU", "a bar per thread, and temperature"],
                    ["Memory", "used and swap"],
                    ["GPU", "load and VRAM"],
                    ["Network", "down and up; full is your fastest"],
                ]
                Column {
                    required property var modelData
                    required property int index
                    // Placed under its widget once the panel is laid out.
                    property real limit: 1280 - 68
                    y: big.y + big.height + 22
                    width: limit - x
                    spacing: 4
                    Text {
                        text: modelData[0]
                        color: win.text
                        font { family: "Inter"; weight: Font.DemiBold; pixelSize: 18 }
                    }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: modelData[1]
                        color: win.muted
                        font { family: "JetBrains Mono"; pixelSize: 14 }
                    }
                }
            }
        }
    }

    Timer {
        id: place
        interval: 800
        running: true
        onTriggered: {
            if (win.mode === "widgets") {
                for (let i = 0; i < 4; i++) {
                    const w = widgets.itemAt(i), c = captions.itemAt(i);
                    // Past the widget's padding, under its first bar.
                    c.x = big.x + 4 * (w.mapToItem(panel, 0, 0).x + Kirigami.Units.smallSpacing);
                    if (i < 3) {
                        c.limit = big.x + 4 * widgets.itemAt(i + 1).mapToItem(panel, 0, 0).x - 20;
                    }
                }
            }
            grab.start();
        }
    }
    Timer {
        id: grab
        interval: 700
        onTriggered: win.contentItem.grabToImage(r => {
            r.saveToFile(win.args[win.args.length - 1]);
            Qt.quit();
        })
    }
}
'''

TR = r'''
.pragma library
function i18n(text) {
    for (let i = 1; i < arguments.length; i++) {
        text = text.replace("%" + i, arguments[i]);
    }
    return text;
}
function i18nc(context, text) {
    return i18n.apply(null, Array.prototype.slice.call(arguments, 1));
}
'''


def main():
    out_dir = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else os.path.join(REPO, ".github"))
    with tempfile.TemporaryDirectory() as tmp:
        ui = os.path.join(tmp, "ui")
        shutil.copytree(os.path.join(REPO, "plasmoid/contents/ui"), ui)
        for name in os.listdir(ui):
            path = os.path.join(ui, name)
            if not name.endswith(".qml") or name in ("main.qml", "configGeneral.qml"):
                continue
            src = open(path).read()
            if "i18n" in src:
                src = re.sub(r"\bi18n(c?)\(", r"Tr.i18n\1(", src)
                src = src.replace("import QtQuick\n", 'import QtQuick\nimport "Tr.js" as Tr\n', 1)
                open(path, "w").write(src)
        open(os.path.join(ui, "Tr.js"), "w").write(TR)
        scene = os.path.join(ui, "Banner.qml")
        open(scene, "w").write(SCENE.replace("@FONTS@", FONTS).replace("@FAKE@", FAKE))
        env = dict(os.environ, QT_QPA_PLATFORM="offscreen", QT_FORCE_STDERR_LOGGING="1",
                   QT_LOGGING_RULES="kf.i18n=false;kf.windowsystem=false")
        panel = os.path.join(tmp, "panel.png")
        for mode, scale, out in (
            ("panel", 8, panel),
            ("banner", 2, os.path.join(out_dir, "banner.png")),
            ("widgets", 2, os.path.join(out_dir, "widgets.png")),
        ):
            subprocess.run([QML, scene, "--", mode, panel, out], env=dict(env, QT_SCALE_FACTOR=str(scale)),
                           check=True, timeout=30)
            if mode != "panel":
                print(f"wrote {out}")


if __name__ == "__main__":
    main()
