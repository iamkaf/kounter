pragma ComponentBehavior: Bound

// One bar per CPU thread, filled to its load, the full height of the panel.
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
        Meter {
            required property int index
            width: root.barWidth
            height: root.barHeight
            color: root.track
            fill: root.color
            value: (root.values[index] || 0) / 100
        }
    }
}
