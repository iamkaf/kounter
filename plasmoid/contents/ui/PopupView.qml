pragma ComponentBehavior: Bound

// The popup that opens on a click: the headline number, the last minute, per-thread load
// (CPU), the busiest processes, and a button that opens the app.
import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents
import "Format.js" as Format

Item {
    id: root

    required property var info
    required property var collector
    // Opens the widget's settings.
    signal configure()

    readonly property string metric: info.metric
    readonly property font monoFont: Qt.font({
        family: Kirigami.Theme.defaultFont.family,
        pointSize: Kirigami.Theme.defaultFont.pointSize,
        features: { "tnum": 1 },
    })

    implicitWidth: Kirigami.Units.gridUnit * 21
    implicitHeight: layout.implicitHeight + Kirigami.Units.largeSpacing * 2
    Layout.minimumWidth: implicitWidth
    Layout.minimumHeight: implicitHeight
    Layout.preferredWidth: implicitWidth
    Layout.preferredHeight: implicitHeight

    ColumnLayout {
        id: layout
        anchors.fill: parent
        anchors.margins: Kirigami.Units.largeSpacing
        spacing: Kirigami.Units.largeSpacing

        RowLayout {
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing * 2
            Text {
                text: root.info.title
                font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.15
                font.weight: Font.DemiBold
                color: Kirigami.Theme.textColor
                Layout.alignment: Qt.AlignBaseline
            }
            Text {
                text: root.info.headline
                font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.6
                font.weight: Font.DemiBold
                font.features: { "tnum": 1 }
                color: Kirigami.Theme.textColor
                Layout.alignment: Qt.AlignBaseline
            }
            Item {
                Layout.fillWidth: true
            }
            PlasmaComponents.ToolButton {
                icon.name: "configure"
                display: PlasmaComponents.AbstractButton.IconOnly
                text: i18n("Configure…")
                onClicked: root.configure()
                PlasmaComponents.ToolTip.text: text
                PlasmaComponents.ToolTip.visible: hovered
            }
        }
        Text {
            Layout.fillWidth: true
            Layout.topMargin: -Kirigami.Units.largeSpacing + 2
            text: root.info.subtitle
            wrapMode: Text.Wrap
            color: Kirigami.Theme.textColor
            opacity: 0.7
        }

        // The last minute.
        Item {
            visible: root.info.available
            Layout.fillWidth: true
            Layout.preferredHeight: Kirigami.Units.gridUnit * 3.5
            Repeater {
                model: [0.25, 0.5, 0.75]
                Rectangle {
                    required property real modelData
                    width: parent.width
                    height: 1
                    y: Math.round(parent.height * modelData)
                    color: Kirigami.Theme.textColor
                    opacity: 0.08
                }
            }
            Sparkline {
                anchors.fill: parent
                values: root.collector.history
                slots: 60
                color: root.info.color
                filled: true
                max: root.metric === "network" ? 0 : 100
                minMax: 16000
            }
        }

        // One tile per hardware thread, in two rows.
        Grid {
            id: heat
            visible: root.metric === "cpu" && root.info.available && root.collector.threads.length > 0
            // The tiles share the popup's width; sizing them from the grid's own width would
            // feed back into it.
            readonly property real available: layout.width
            readonly property int count: root.collector.threads.length
            columns: count <= 12 ? Math.max(count, 1) : Math.ceil(count / 2)
            spacing: 4
            Repeater {
                model: root.collector.threads
                Rectangle {
                    required property real modelData
                    width: Math.floor((heat.available - heat.spacing * (heat.columns - 1)) / heat.columns)
                    height: Kirigami.Units.gridUnit * 0.8
                    radius: 3
                    color: Qt.alpha(root.info.color, 0.10 + Math.min(Math.max(modelData / 100, 0), 1) * 0.85)
                }
            }
        }

        // The busiest processes.
        ColumnLayout {
            visible: root.info.available && root.collector.topProcesses.length > 0
            Layout.fillWidth: true
            spacing: 0
            Repeater {
                model: root.collector.topProcesses
                ColumnLayout {
                    id: entry
                    required property var modelData
                    Layout.fillWidth: true
                    spacing: 0
                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: 1
                        color: Kirigami.Theme.textColor
                        opacity: 0.1
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        Layout.topMargin: Kirigami.Units.smallSpacing * 1.5
                        Layout.bottomMargin: Kirigami.Units.smallSpacing * 1.5
                        Text {
                            Layout.fillWidth: true
                            text: entry.modelData.name
                            elide: Text.ElideRight
                            color: Kirigami.Theme.textColor
                        }
                        Text {
                            text: root.metric === "memory" ? Format.bytes(entry.modelData.value) : root.metric === "cpu" ? entry.modelData.value.toFixed(1) + "%" : Format.percent(entry.modelData.value)
                            font: root.monoFont
                            color: Kirigami.Theme.textColor
                        }
                    }
                }
            }
        }

        PlasmaComponents.Button {
            Layout.fillWidth: true
            text: i18n("Open Kounter")
            enabled: root.collector.running
            onClicked: root.collector.showApp()
        }
    }
}
