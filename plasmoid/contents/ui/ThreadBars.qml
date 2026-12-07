pragma ComponentBehavior: Bound

// One bar per CPU thread, filled to its load, on a faint track the full height of the panel.
// Readable from across the room by shape alone.
import QtQuick

Row {
    id: root

    // Load per thread, 0 to 100.
    property var values: []
    property color color: "#5CC8FF"
    property color track: Qt.alpha(color, 0.18)
    property real barWidth: 3
    // Height of the bars; the row is as tall.
    property real barHeight: 24

    spacing: Math.max(1, Math.round(barWidth / 2))
    height: barHeight

    Repeater {
        model: root.values.length
        Rectangle {
            id: bar
            required property int index
            readonly property real load: Math.min(Math.max(root.values[index] || 0, 0), 100) / 100
            width: root.barWidth
            height: root.barHeight
            radius: 1
            color: root.track
            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                // Never quite empty, so an idle thread still shows where it is.
                height: Math.max(1, parent.height * bar.load)
                radius: 1
                color: root.color
                Behavior on height {
                    NumberAnimation { duration: 250; easing.type: Easing.OutCubic }
                }
                Behavior on color {
                    ColorAnimation { duration: 250 }
                }
            }
        }
    }
}
