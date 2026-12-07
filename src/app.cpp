// Instance Qt créée côté C++ : `Qt.labs.platform` (icône de la zone de
// notification + menu) exige une `QApplication` (Qt Widgets), que `cxx-qt-lib`
// ne sait pas construire. L'instance vit aussi longtemps que le processus.

#include <QApplication>
#include <QString>

namespace {

QApplication *appInstance = nullptr;

} // namespace

extern "C" {

void mic_wifi_app_create(const char *desktopFileName)
{
    if (appInstance != nullptr) {
        return;
    }

    static int argc = 1;
    static char name[] = "mic-wifi";
    static char *argv[] = {name, nullptr};

    appInstance = new QApplication(argc, argv);
    appInstance->setApplicationName(QStringLiteral("mic-wifi"));
    appInstance->setApplicationDisplayName(
        QStringLiteral("Micro Karaoké Sans Fil & Alarme"));

    if (desktopFileName != nullptr) {
        appInstance->setDesktopFileName(
            QString::fromUtf8(desktopFileName));
    }
}

int mic_wifi_app_exec()
{
    if (appInstance == nullptr) {
        return 1;
    }
    return appInstance->exec();
}

} // extern "C"
