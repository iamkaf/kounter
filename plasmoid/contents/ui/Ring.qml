// A ring gauge: the track all the way round, and the value clockwise from the top.
import QtQuick
import QtQuick.Shapes

Shape {
    id: root

    // 0 to 1.
    property real value: 0
    property color color: "#FFA94D"
    property color track: Qt.alpha(color, 0.2)
    property real lineWidth: Math.max(2, width / 6)

    Behavior on value {
        NumberAnimation { duration: 250; easing.type: Easing.OutCubic }
    }
    Behavior on color {
        ColorAnimation { duration: 250 }
    }

    preferredRendererType: Shape.CurveRenderer
    readonly property real radius: (Math.min(width, height) - lineWidth) / 2

    ShapePath {
        strokeColor: root.track
        strokeWidth: root.lineWidth
        fillColor: "transparent"
        PathAngleArc {
            centerX: root.width / 2
            centerY: root.height / 2
            radiusX: root.radius
            radiusY: root.radius
            startAngle: 0
            sweepAngle: 360
        }
    }
    ShapePath {
        strokeColor: root.value > 0 ? root.color : "transparent"
        strokeWidth: root.lineWidth
        fillColor: "transparent"
        capStyle: ShapePath.RoundCap
        PathAngleArc {
            centerX: root.width / 2
            centerY: root.height / 2
            radiusX: root.radius
            radiusY: root.radius
            startAngle: -90
            sweepAngle: 360 * Math.min(Math.max(root.value, 0), 1)
        }
    }
}
