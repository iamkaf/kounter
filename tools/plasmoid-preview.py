#!/usr/bin/env python3
"""Render the panel widget offscreen to a PNG, with live data from a running collector.

Plasma's own preview tool (plasmoidviewer, from plasma-sdk) isn't needed: everything but
main.qml takes what it needs from Plasma as properties, so the stock `qml` runtime can load
the views directly. This draws each metric's compact view at the panel thicknesses the widget
adapts to (28, 36 and 48 px, and a vertical panel), and its popup, on a dark panel.

    tools/plasmoid-preview.py out.png

Plasma gives widgets `i18n()`; outside it, the copy this loads calls a small stand-in that
fills in `%1`, `%2`… and doesn't translate.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
QML = "/usr/lib64/qt6/bin/qml"

PREVIEW = r'''
import QtQuick
import QtQuick.Layouts
import QtQuick.Window
import org.kde.kirigami as Kirigami

Window {
    id: win
    width: 980
    height: 760
    visible: true

    readonly property var metrics: ["cpu", "memory", "gpu", "network"]

    // One poller and model per metric, as each widget on a panel would have.
    Collector { id: cpuC; metric: "cpu"; detailed: true }
    Collector { id: memC; metric: "memory"; detailed: true }
    Collector { id: gpuC; metric: "gpu"; detailed: true }
    Collector { id: netC; metric: "network"; detailed: true }
    readonly property var collectors: [cpuC, memC, gpuC, netC]
    MetricInfo { id: cpuI; collector: cpuC; metric: "cpu" }
    MetricInfo { id: memI; collector: memC; metric: "memory" }
    MetricInfo { id: gpuI; collector: gpuC; metric: "gpu" }
    MetricInfo { id: netI; collector: netC; metric: "network" }
    readonly property var infos: [cpuI, memI, gpuI, netI]

    component Panel: Rectangle {
        property real thickness: 36
        color: "#23262B"
        border.color: "#33373D"
        radius: 6
        implicitHeight: thickness
        implicitWidth: strip.implicitWidth + 16
        RowLayout {
            id: strip
            anchors.centerIn: parent
            spacing: 14
            Repeater {
                model: 4
                CompactView {
                    required property int index
                    info: win.infos[index]
                    collector: win.collectors[index]
                    thickness: parent.parent.thickness
                }
            }
        }
    }

    Rectangle {
    id: page
    anchors.fill: parent
    color: "#16181C"
    // Offscreen, Kirigami has no color scheme to follow; use a dark one like the mockups'.
    Kirigami.Theme.inherit: false
    Kirigami.Theme.textColor: "#E9EBEE"
    Kirigami.Theme.backgroundColor: "#1E2126"
    Kirigami.Theme.highlightColor: "#3DAEE9"

    ColumnLayout {
        x: 24
        y: 24
        spacing: 18
        Repeater {
            model: [28, 36, 48]
            ColumnLayout {
                required property int modelData
                spacing: 6
                Text { text: modelData + " px panel"; color: "#A2A8B3"; font.pixelSize: 12 }
                Panel { thickness: modelData }
            }
        }
        RowLayout {
            spacing: 24
            Layout.topMargin: 12
            ColumnLayout {
                Layout.alignment: Qt.AlignTop
                spacing: 6
                Text { text: "vertical, 56 px"; color: "#A2A8B3"; font.pixelSize: 12 }
                Rectangle {
                    color: "#23262B"
                    border.color: "#33373D"
                    radius: 6
                    implicitWidth: 56
                    implicitHeight: col.implicitHeight + 12
                    ColumnLayout {
                        id: col
                        anchors.centerIn: parent
                        spacing: 10
                        Repeater {
                            model: 4
                            CompactView {
                                required property int index
                                info: win.infos[index]
                                collector: win.collectors[index]
                                vertical: true
                                thickness: 56
                            }
                        }
                    }
                }
            }
            Repeater {
                model: [0, 2]
                Rectangle {
                    required property int modelData
                    Layout.alignment: Qt.AlignTop
                    color: "#1E2126"
                    border.color: "#33373D"
                    radius: 10
                    implicitWidth: pop.implicitWidth
                    implicitHeight: pop.implicitHeight
                    PopupView {
                        id: pop
                        anchors.fill: parent
                        info: win.infos[parent.modelData]
                        collector: win.collectors[parent.modelData]
                    }
                }
            }
        }
    }

    }

    Timer {
        interval: 3500
        running: true
        onTriggered: win.contentItem.grabToImage(r => {
            r.saveToFile(Qt.application.arguments[Qt.application.arguments.length - 1]);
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
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    out = os.path.abspath(sys.argv[1])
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
        open(os.path.join(ui, "Preview.qml"), "w").write(PREVIEW)
        env = dict(os.environ, QT_QPA_PLATFORM="offscreen", QT_FORCE_STDERR_LOGGING="1",
                   QT_LOGGING_RULES="kf.i18n=false;kf.windowsystem=false")
        subprocess.run([QML, os.path.join(ui, "Preview.qml"), "--", out], env=env, check=True, timeout=30)
    print(f"wrote {out}")


if __name__ == "__main__":
    main()
