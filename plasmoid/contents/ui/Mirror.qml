// Network at a glance: download as an area rising above a midline, upload hanging below it,
// both on one scale, newest at the right edge.
import QtQuick
import QtQuick.Shapes

Shape {
    id: root

    property var down: []
    property var up: []
    property color color: "#9BDCFF"
    // The top edge never stands for less than this many bytes per second, so an idle link
    // stays flat instead of magnifying noise.
    property real minMax: 16000
    // Points across the width; fewer values leave the left part empty.
    property int slots: 30

    preferredRendererType: Shape.CurveRenderer

    readonly property real ceiling: {
        let m = minMax;
        for (const v of down) {
            m = Math.max(m, v);
        }
        for (const v of up) {
            m = Math.max(m, v);
        }
        return m * 1.1;
    }

    // The area between the midline and the values, above (sign -1) or below (+1) it.
    function area(values, sign) {
        const n = values.length;
        if (n < 2 || width <= 0 || height <= 0) {
            return [];
        }
        const count = Math.max(slots, n);
        const step = width / (count - 1);
        const first = count - n;
        const mid = height / 2;
        const pts = [Qt.point(first * step, mid)];
        for (let i = 0; i < n; i++) {
            const t = Math.min(Math.max(values[i] / ceiling, 0), 1);
            pts.push(Qt.point((first + i) * step, mid + sign * (mid - 1) * t));
        }
        pts.push(Qt.point((first + n - 1) * step, mid));
        return pts;
    }

    ShapePath {
        strokeColor: Qt.alpha(root.color, 0.25)
        strokeWidth: 1
        fillColor: "transparent"
        PathPolyline {
            path: [Qt.point(0, root.height / 2), Qt.point(root.width, root.height / 2)]
        }
    }
    ShapePath {
        strokeColor: "transparent"
        fillColor: Qt.alpha(root.color, 0.85)
        PathPolyline {
            path: root.area(root.down, -1)
        }
    }
    ShapePath {
        strokeColor: "transparent"
        fillColor: Qt.alpha(root.color, 0.45)
        PathPolyline {
            path: root.area(root.up, 1)
        }
    }
}
