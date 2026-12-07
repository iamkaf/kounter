import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kcmutils as KCM
import org.kde.kirigami as Kirigami

KCM.SimpleKCM {
    property string cfg_metric
    property alias cfg_followAccent: accent.checked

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
            Component.onCompleted: currentIndex = Math.max(0, indexOfValue(cfg_metric))
            onActivated: cfg_metric = currentValue
        }
        QQC2.CheckBox {
            id: accent
            text: i18n("Draw the CPU in the system accent color")
        }
        QQC2.Label {
            text: i18n("Add one widget for each metric you want on the panel.")
            opacity: 0.7
        }
    }
}
