import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kcmutils as KCM
import org.kde.kirigami as Kirigami
import org.kde.kquickcontrols as KQuickControls
import "Colors.js" as Colors

KCM.SimpleKCM {
    id: page

    property string cfg_metric
    property string cfg_colorMode
    property string cfg_customColor
    property bool cfg_followAccent
    property string cfg_cpuBars
    property bool cfg_secondBar
    property bool cfg_countEncoder

    // The color the widget draws in now. A widget set up by Kounter 0.1 has no colorMode yet.
    readonly property string colorMode: cfg_colorMode || (cfg_followAccent && cfg_metric === "cpu" ? "accent" : "kounter")
    readonly property color kounterColor: Colors.metricColor(cfg_metric, Kirigami.Theme.textColor)

    component Swatch: Rectangle {
        implicitWidth: Kirigami.Units.gridUnit
        implicitHeight: Kirigami.Units.gridUnit
        radius: 3
        border.color: Qt.alpha(Kirigami.Theme.textColor, 0.25)
    }

    Kirigami.FormLayout {
        QQC2.ComboBox {
            Kirigami.FormData.label: i18n("Show:")
            textRole: "text"
            valueRole: "value"
            model: [
                { value: "cpu", text: i18n("CPU") },
                { value: "memory", text: i18n("Memory") },
                { value: "gpu", text: i18n("GPU") },
                { value: "network", text: i18n("Network") },
            ]
            Component.onCompleted: currentIndex = Math.max(0, indexOfValue(page.cfg_metric))
            onActivated: page.cfg_metric = currentValue
        }

        Item {
            Kirigami.FormData.isSection: true
        }

        RowLayout {
            Kirigami.FormData.label: i18n("Color:")
            QQC2.RadioButton {
                text: i18n("Kounter's")
                checked: page.colorMode === "kounter"
                onToggled: page.cfg_colorMode = "kounter"
            }
            Swatch {
                color: page.kounterColor
            }
        }
        RowLayout {
            QQC2.RadioButton {
                text: i18n("Plasma's accent color")
                checked: page.colorMode === "accent"
                onToggled: page.cfg_colorMode = "accent"
            }
            Swatch {
                color: Kirigami.Theme.highlightColor
            }
        }
        RowLayout {
            QQC2.RadioButton {
                text: i18n("Custom:")
                checked: page.colorMode === "custom"
                onToggled: {
                    page.cfg_colorMode = "custom";
                    if (page.cfg_customColor === "") {
                        page.cfg_customColor = picker.color.toString();
                    }
                }
            }
            KQuickControls.ColorButton {
                id: picker
                showAlphaChannel: false
                dialogTitle: i18n("Widget color")
                color: page.cfg_customColor || page.kounterColor
                onAccepted: color => {
                    page.cfg_customColor = color.toString();
                    page.cfg_colorMode = "custom";
                }
            }
        }

        Item {
            Kirigami.FormData.isSection: true
        }

        QQC2.ComboBox {
            visible: page.cfg_metric === "cpu"
            Kirigami.FormData.label: i18n("Bars:")
            textRole: "text"
            valueRole: "value"
            model: [
                { value: "threads", text: i18n("One per thread") },
                { value: "cores", text: i18n("One per core") },
                { value: "total", text: i18n("One for the whole CPU") },
            ]
            Component.onCompleted: currentIndex = Math.max(0, indexOfValue(page.cfg_cpuBars))
            onActivated: page.cfg_cpuBars = currentValue
        }
        QQC2.CheckBox {
            Kirigami.FormData.label: page.cfg_metric === "cpu" ? "" : i18n("Bars:")
            text: ({ cpu: i18n("Temperature beside the load"), memory: i18n("Swap beside memory"), gpu: i18n("Video memory beside the load"), network: i18n("Upload beside download") })[page.cfg_metric] || ""
            checked: page.cfg_secondBar
            onToggled: page.cfg_secondBar = checked
        }
        QQC2.CheckBox {
            visible: page.cfg_metric === "gpu"
            text: i18n("Count the video encoder in the load")
            checked: page.cfg_countEncoder
            onToggled: page.cfg_countEncoder = checked
        }

        Item {
            Kirigami.FormData.isSection: true
        }

        QQC2.Label {
            text: i18n("Add one widget for each metric you want on the panel.")
            opacity: 0.7
        }
    }
}
