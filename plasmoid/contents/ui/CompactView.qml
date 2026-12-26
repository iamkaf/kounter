pragma ComponentBehavior: Bound

// The widget on the panel, made to be read from across the room: on a horizontal panel it is
// all bars the panel's height, solid blocks of color that read where lines and small numbers
// don't.
//   CPU: a bar per thread, filled to its load, and a narrow one for the temperature, 0 to 100 °C,
//   red only from 90 °C
//   memory: a thick bar for RAM, and a narrow one for swap when there is swap
//   GPU: a thick bar for load, and a lighter one for video memory
//   network: a thick bar for download and a lighter one for upload, on a log scale
// Everything is drawn in the metric's own color, and turns red only past a threshold (see
// MetricInfo.alarm). The numbers are in the tooltip and the popup. Under 24 px it falls back to a dot and the number. On a vertical panel it
// stacks: graph, bar or ring, then the number, then a small label.
import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Item {
    id: root

    required property var info
    required property var collector
    property bool vertical: false
    // CPU: a bar per "threads", per "cores", or one for the "total".
    property string cpuBars: "threads"
    // The second bar: temperature, swap, video memory or upload.
    property bool secondBar: true
    readonly property bool perThreadBars: metric === "cpu" && cpuBars !== "total"
    // The panel's thickness, in pixels.
    property real thickness: vertical ? width : height

    readonly property string size: thickness < 24 ? "small" : "glance"
    readonly property string metric: info.metric

    readonly property font numberFont: Qt.font({
        family: Kirigami.Theme.defaultFont.family,
        pixelSize: Math.round(Math.min(Math.max(thickness * 0.4, 12), 15)),
        weight: Font.DemiBold,
        features: { "tnum": 1 },
    })
    readonly property font smallFont: Qt.font({
        family: Kirigami.Theme.smallFont.family,
        pixelSize: Math.round(Math.min(Math.max(thickness * 0.24, 9), 11)),
        weight: Font.Medium,
        features: { "tnum": 1 },
    })

    implicitWidth: vertical ? thickness : (glance.visible ? glance.implicitWidth : row.implicitWidth) + Kirigami.Units.smallSpacing * 2
    implicitHeight: vertical ? column.implicitHeight + Kirigami.Units.smallSpacing * 2 : thickness
    Layout.preferredWidth: implicitWidth
    Layout.minimumWidth: vertical ? 0 : implicitWidth
    Layout.preferredHeight: implicitHeight
    Layout.minimumHeight: vertical ? implicitHeight : 0

    // The small graph, bar or ring of a vertical panel.
    component Mini: Item {
        id: mini
        property real length: 44
        implicitWidth: root.metric === "gpu" ? Math.round(root.thickness * 0.45) : root.metric === "memory" ? 32 : length
        implicitHeight: root.metric === "gpu" ? implicitWidth : root.metric === "memory" ? 5 : Math.round(root.thickness * 0.42)

        Sparkline {
            anchors.fill: parent
            visible: root.metric === "cpu" || root.metric === "network"
            values: root.collector.spark
            color: root.info.color
            max: root.metric === "network" ? 0 : 100
            minMax: 16000
            slots: root.collector.sparkPoints
        }
        Bar {
            anchors.fill: parent
            visible: root.metric === "memory"
            value: root.info.fraction
            fill: root.info.color
        }
        Ring {
            anchors.fill: parent
            visible: root.metric === "gpu"
            value: root.info.fraction
            color: root.info.color
        }
    }

    // The widest text each slot can hold, so the widget keeps its width as the numbers change
    // and doesn't push its neighbours around the panel. Digits are tabular, so 8s stand for any.
    TextMetrics { id: percentWidth; font: root.numberFont; text: "100%" }
    TextMetrics { id: extraWidth; font: root.smallFont; text: "100°" }
    TextMetrics { id: downWidth; font: root.size === "small" ? root.numberFont : root.smallFont; text: "↓88.8" }
    TextMetrics { id: upWidth; font: root.smallFont; text: "↑88.8" }
    TextMetrics { id: unitWidth; font: root.smallFont; text: "MiB/s" }
    TextMetrics { id: unitWidthG; font: root.smallFont; text: "GiB/s" }

    // The number; network shows both directions.
    component Value: Item {
        id: valueItem
        property bool stacked: false
        implicitWidth: root.metric === "network" && root.info.available ? net.implicitWidth : num.implicitWidth
        implicitHeight: root.metric === "network" && root.info.available ? net.implicitHeight : num.implicitHeight

        Row {
            id: num
            visible: !(root.metric === "network" && root.info.available)
            spacing: 4
            Text {
                width: Math.max(Math.ceil(implicitWidth), Math.ceil(percentWidth.advanceWidth) + 1)
                text: root.info.value
                font: root.numberFont
                color: Kirigami.Theme.textColor
            }
            Text {
                // Not on a vertical panel, which has no room beside the number.
                visible: text !== "" && root.size !== "small" && !valueItem.stacked
                width: Math.max(Math.ceil(implicitWidth), Math.ceil(extraWidth.advanceWidth) + 1)
                anchors.baseline: parent.children[0].baseline
                text: root.info.extra
                font: root.smallFont
                color: Kirigami.Theme.textColor
                opacity: 0.65
            }
        }
        // ↓12.4 ↑0.8 MiB/s: the arrows' numbers stacked, the unit beside them.
        Row {
            id: net
            visible: !num.visible
            spacing: 4
            Column {
                anchors.verticalCenter: parent.verticalCenter
                Text {
                    width: Math.max(Math.ceil(implicitWidth), Math.ceil(downWidth.advanceWidth) + 1)
                    text: "↓" + root.info.ratePair[0]
                    font: root.size === "small" ? root.numberFont : root.smallFont
                    color: Kirigami.Theme.textColor
                }
                Text {
                    visible: root.size !== "small"
                    width: Math.max(Math.ceil(implicitWidth), Math.ceil(upWidth.advanceWidth) + 1)
                    text: "↑" + root.info.ratePair[1]
                    font: root.smallFont
                    color: Kirigami.Theme.textColor
                    opacity: 0.75
                }
            }
            Text {
                visible: !valueItem.stacked
                anchors.verticalCenter: parent.verticalCenter
                width: Math.max(Math.ceil(implicitWidth), Math.ceil(Math.max(unitWidth.advanceWidth, unitWidthG.advanceWidth)) + 1)
                text: root.info.ratePair[2]
                font: root.smallFont
                color: Kirigami.Theme.textColor
                opacity: 0.65
            }
        }
    }

    // Thin panels: a dot in the metric's color, and the number.
    RowLayout {
        id: row
        visible: !root.vertical && root.size === "small"
        anchors.centerIn: parent
        spacing: Kirigami.Units.smallSpacing * 2

        Rectangle {
            Layout.alignment: Qt.AlignVCenter
            implicitWidth: 6
            implicitHeight: 6
            radius: 3
            color: root.info.liveColor
        }
        Value {
            Layout.alignment: Qt.AlignVCenter
        }
    }

    // Everything else on a horizontal panel: bars the panel's height. Their width depends only
    // on the panel and the machine, never on the numbers, so the panel doesn't shift.
    Item {
        id: glance
        visible: !root.vertical && root.size === "glance"
        anchors.centerIn: parent
        readonly property real h: Math.max(root.thickness - 4, 1)
        // A thick bar, and the gap between bars.
        readonly property real thick: Math.max(6, Math.round(h * 0.42))
        readonly property real gap: Math.max(2, Math.round(h * 0.12))
        readonly property color track: Qt.alpha(Kirigami.Theme.textColor, 0.12)
        implicitHeight: h
        implicitWidth: strip.implicitWidth

        // The main bar (or the CPU's bar per thread), then a second, lighter or narrower one.
        Row {
            id: strip
            spacing: glance.gap
            height: glance.h

            ThreadBars {
                visible: root.perThreadBars
                // Per core once the collector has answered, per thread until then (or from a
                // collector too old to say). Before the first reply, empty bars as many as the
                // machine has threads.
                // Without a reply, as many empty bars as the CPU had at the last one (or 4, if
                // there never was one), so the panel doesn't reflow while the collector is away.
                values: root.cpuBars === "cores" && root.collector.cores.length > 0 ? root.collector.cores
                    : root.collector.threads.length > 0 ? root.collector.threads
                    : new Array(root.info.s.cpu_threads || root.collector.knownThreads || 4).fill(0)
                color: root.info.liveColor
                track: glance.track
                barHeight: glance.h
                barWidth: Math.max(2, Math.round(glance.h * 0.1))
            }
            Meter {
                visible: !root.perThreadBars
                width: glance.thick
                height: glance.h
                color: glance.track
                fill: root.info.liveColor
                value: root.metric === "network" ? root.info.downFraction : root.info.fraction
            }
            Meter {
                // Nothing to show for memory without swap, or a CPU without a sensor.
                visible: root.secondBar && (root.metric !== "memory" || root.info.hasSwap) && (root.metric !== "cpu" || root.info.hasCpuTemp)
                width: root.metric === "memory" || root.metric === "cpu" ? Math.max(3, Math.round(glance.thick / 2)) : glance.thick
                height: glance.h
                color: glance.track
                fill: Qt.alpha(root.metric === "cpu" ? root.info.cpuTempColor : root.info.liveColor, 0.55)
                value: ({ cpu: root.info.cpuTempFraction, memory: root.info.swapFraction, gpu: root.info.vramFraction, network: root.info.upFraction })[root.metric] || 0
            }
        }
    }

    ColumnLayout {
        id: column
        visible: root.vertical
        anchors.centerIn: parent
        width: root.thickness - Kirigami.Units.smallSpacing * 2
        spacing: 2
        // A narrow vertical panel: nothing spills into the neighbours.
        clip: true

        Mini {
            Layout.alignment: Qt.AlignHCenter
            length: column.width
        }
        Value {
            Layout.alignment: Qt.AlignHCenter
            stacked: true
        }
        Text {
            Layout.alignment: Qt.AlignHCenter
            text: root.metric === "network" && root.info.available ? root.info.ratePair[2] : root.info.shortLabel
            font: root.smallFont
            color: Kirigami.Theme.textColor
            opacity: 0.65
        }
    }
}
