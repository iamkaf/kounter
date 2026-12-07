// Kounter's color for each metric, as in the app's theme. Memory's light grey would vanish on
// a light panel, so it follows the theme's text color instead.
.pragma library

function metricColor(metric, textColor) {
    return ({ cpu: "#5CC8FF", memory: textColor, gpu: "#FFA94D", network: "#9BDCFF" })[metric] || "#9BDCFF";
}
