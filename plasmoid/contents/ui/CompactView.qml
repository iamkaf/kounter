pragma ComponentBehavior: Bound

// The widget on the panel. What it shows depends on the panel's thickness:
//   under 32 px: a dot and the number
//   under 44 px: a small graph (CPU, network), bar (memory) or ring (GPU), and the number
//   44 px and up: a label over the number, and a filled graph of the last minute
// On a vertical panel it stacks: graph, bar or ring, then the number, then a small label.
import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Item {
    id: root

    required property var info
    required property var collector
    property bool vertical: false
    // The panel's thickness, in pixels.
    property real thickness: vertical ? width : height

    readonly property string size: thickness < 32 ? "small" : thickness < 44 ? "medium" : "large"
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

    implicitWidth: vertical ? thickness : row.implicitWidth + Kirigami.Units.smallSpacing * 2
    implicitHeight: vertical ? column.implicitHeight + Kirigami.Units.smallSpacing * 2 : thickness
    Layout.preferredWidth: implicitWidth
    Layout.minimumWidth: vertical ? 0 : implicitWidth
    Layout.preferredHeight: implicitHeight
    Layout.minimumHeight: vertical ? implicitHeight : 0

    // The small graph, bar or ring of the middle size.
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
    TextMetrics { id: unitWidth; font: root.smallFont; text: "MB/s" }
    TextMetrics { id: unitWidthG; font: root.smallFont; text: "GB/s" }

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
                visible: text !== "" && root.size !== "small"
                width: Math.max(Math.ceil(implicitWidth), Math.ceil(extraWidth.advanceWidth) + 1)
                anchors.baseline: parent.children[0].baseline
                text: root.info.extra
                font: root.smallFont
                color: Kirigami.Theme.textColor
                opacity: 0.65
            }
        }
        // ↓12.4 ↑0.8 MB/s: the arrows' numbers stacked, the unit beside them.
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

    RowLayout {
        id: row
        visible: !root.vertical
        anchors.centerIn: parent
        spacing: Kirigami.Units.smallSpacing * 2

        Rectangle {
            visible: root.size === "small"
            Layout.alignment: Qt.AlignVCenter
            implicitWidth: 6
            implicitHeight: 6
            radius: 3
            color: root.info.color
        }
        Mini {
            visible: root.size === "medium"
            Layout.alignment: Qt.AlignVCenter
        }
        ColumnLayout {
            Layout.alignment: Qt.AlignVCenter
            spacing: 0
            Text {
                // Network's two lines fill the panel already.
                visible: root.size === "large" && root.metric !== "network"
                text: root.info.shortLabel
                font: root.smallFont
                color: Kirigami.Theme.textColor
                opacity: 0.65
            }
            Value {}
        }
        // A Shape takes its implicit size from its path, which follows its size: inside a
        // layout that never settles. Size a plain Item instead and fill it.
        Item {
            visible: root.size === "large"
            Layout.alignment: Qt.AlignVCenter
            implicitWidth: Math.round(root.thickness * 1.5)
            implicitHeight: Math.round(root.thickness * 0.5)
            Sparkline {
                anchors.fill: parent
                values: root.collector.spark
                color: root.info.color
                filled: true
                max: root.metric === "network" ? 0 : 100
                minMax: 16000
                slots: root.collector.sparkPoints
            }
        }
    }

    ColumnLayout {
        id: column
        visible: root.vertical
        anchors.centerIn: parent
        width: root.thickness - Kirigami.Units.smallSpacing * 2
        spacing: 2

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
