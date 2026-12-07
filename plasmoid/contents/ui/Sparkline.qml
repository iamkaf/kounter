// A line through the values, newest at the right edge, optionally with the area under it
// filled. Drawn with QtQuick Shapes.
import QtQuick
import QtQuick.Shapes

Shape {
    id: root

    property var values: []
    property color color: "#5CC8FF"
    // The value at the top edge; 0 scales to the largest value shown.
    property real max: 100
    // When scaling, the top edge never goes below this.
    property real minMax: 1
    property bool filled: false
    property real lineWidth: 1.5
    // Points across the width; fewer values leave the left part empty.
    property int slots: 30

    preferredRendererType: Shape.CurveRenderer

    readonly property real ceiling: {
        if (max > 0) {
            return max;
        }
        let m = minMax;
        for (const v of values) {
            m = Math.max(m, v);
        }
        return m * 1.15;
    }
    readonly property var line: {
        const n = values.length;
        if (n < 2 || width <= 0 || height <= 0) {
            return [];
        }
        const slotCount = Math.max(slots, n);
        const step = width / (slotCount - 1);
        const inset = lineWidth / 2;
        const first = slotCount - n;
        const pts = [];
        for (let i = 0; i < n; i++) {
            const t = Math.min(Math.max(values[i] / ceiling, 0), 1);
            pts.push(Qt.point((first + i) * step, inset + (height - 2 * inset) * (1 - t)));
        }
        return pts;
    }
    readonly property var area: line.length < 2 ? [] : [Qt.point(line[0].x, height)].concat(line, [Qt.point(line[line.length - 1].x, height)])

    ShapePath {
        strokeColor: "transparent"
        fillColor: root.filled ? Qt.alpha(root.color, 0.12) : "transparent"
        PathPolyline {
            path: root.area
        }
    }
    ShapePath {
        strokeColor: root.color
        strokeWidth: root.lineWidth
        fillColor: "transparent"
        joinStyle: ShapePath.RoundJoin
        capStyle: ShapePath.RoundCap
        PathPolyline {
            path: root.line
        }
    }
}
