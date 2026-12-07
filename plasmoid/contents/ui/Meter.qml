// One bar on a faint track, filled from the bottom: the panel's whole vocabulary, since solid
// blocks of color read from across the room where lines and small numbers don't.
import QtQuick

Rectangle {
    id: root

    // 0 to 1.
    property real value: 0
    property color fill: "#5CC8FF"

    radius: Math.min(2, width / 3)

    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        // Never quite empty, so an idle meter still shows where it is.
        // Whole pixels: the renderer snaps the top, so a fractional height would move the bottom.
        height: Math.max(1, Math.round(parent.height * Math.min(Math.max(root.value, 0), 1)))
        radius: root.radius
        color: root.fill
        Behavior on height {
            NumberAnimation { duration: 250; easing.type: Easing.OutCubic }
        }
        Behavior on color {
            ColorAnimation { duration: 250 }
        }
    }
}
