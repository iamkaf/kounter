// A thin horizontal bar, filled from the left.
import QtQuick

Rectangle {
    id: root

    // 0 to 1.
    property real value: 0
    property color fill: "#C9CDD3"

    implicitHeight: 5
    radius: height / 2
    color: Qt.alpha(root.fill, 0.2)

    Rectangle {
        width: parent.width * Math.min(Math.max(root.value, 0), 1)
        height: parent.height
        radius: parent.radius
        color: root.fill
    }
}
