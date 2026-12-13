// Kounter's panel widget: one metric (CPU, memory, GPU or network) from the Kounter collector,
// which it reads over the session bus. Add one widget per metric.
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.kirigami as Kirigami

PlasmoidItem {
    id: root

    readonly property string metric: Plasmoid.configuration.metric || "cpu"

    // Ids that differ from the views' property names, so `info: metricInfo` can't bind a
    // property to itself.
    Collector {
        id: poller
        metric: root.metric
        detailed: root.expanded
        // The panel view draws lines only on vertical panels.
        wantSpark: Plasmoid.formFactor === PlasmaCore.Types.Vertical
        wantCores: root.metric === "cpu" && Plasmoid.configuration.cpuBars === "cores"
        wantThreads: root.metric === "cpu" && Plasmoid.configuration.cpuBars === "threads"
        // The panel keeps its width while the collector is away, even across restarts.
        knownThreads: Plasmoid.configuration.knownThreads
        onKnownThreadsChanged: {
            if (knownThreads > 0 && knownThreads !== Plasmoid.configuration.knownThreads) {
                Plasmoid.configuration.knownThreads = knownThreads;
            }
        }
    }
    MetricInfo {
        id: metricInfo
        collector: poller
        metric: root.metric
        colorMode: Plasmoid.configuration.colorMode || (Plasmoid.configuration.followAccent && root.metric === "cpu" ? "accent" : "kounter")
        customColor: Plasmoid.configuration.customColor
        countEncoder: Plasmoid.configuration.countEncoder
        textColor: Kirigami.Theme.textColor
        accentColor: Kirigami.Theme.highlightColor
    }

    Plasmoid.icon: "utilities-system-monitor"
    toolTipMainText: metricInfo.title + "  " + metricInfo.headline
    toolTipSubText: metricInfo.subtitle
    preferredRepresentation: compactRepresentation

    compactRepresentation: CompactView {
        info: metricInfo
        collector: poller
        vertical: Plasmoid.formFactor === PlasmaCore.Types.Vertical
        cpuBars: Plasmoid.configuration.cpuBars
        secondBar: Plasmoid.configuration.secondBar

        MouseArea {
            anchors.fill: parent
            onClicked: root.expanded = !root.expanded
        }
    }

    fullRepresentation: PopupView {
        info: metricInfo
        collector: poller
        onConfigure: Plasmoid.internalAction("configure").trigger()
    }
}
