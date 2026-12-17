// Point d'entrée Android : QtActivity charge cette bibliothèque native et
// appelle main(). On y prépare le contexte JNI attendu par CPAL/Oboe, on
// demande la permission micro puis on charge la même interface QML que le
// bureau.

#include <QCoreApplication>
#include <QGuiApplication>
#include <QJniEnvironment>
#include <QJniObject>
#include <QPermissions>
#include <QQmlApplicationEngine>
#include <QUrl>

#include <cstdio>

extern "C" void mic_wifi_cli_init();
extern "C" void mic_wifi_set_android_context(void *java_vm, void *context);

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("mic-wifi"));
    app.setApplicationDisplayName(QStringLiteral("Micro Karaoké Sans Fil & Alarme"));

    // CPAL (backend Oboe) lit le JavaVM et le Context via ndk_context.
    QJniEnvironment jni;
    if (jni.isValid()) {
        const QJniObject context = QNativeInterface::QAndroidApplication::context();
        if (context.isValid())
            mic_wifi_set_android_context(QJniEnvironment::javaVM(), context.object());
    }

    // Android exige une autorisation à l'exécution pour RECORD_AUDIO.
    QMicrophonePermission microphonePermission;
    app.requestPermission(microphonePermission, [](const QPermission &permission) {
        if (permission.status() != Qt::PermissionStatus::Granted)
            std::fprintf(stderr, "mic-wifi: permission micro refusée\n");
    });

    mic_wifi_cli_init();

    QQmlApplicationEngine engine;
    const QUrl url(QStringLiteral("qrc:/qt/qml/com/wirelessmic/alarm/qml/Main.qml"));
    QObject::connect(
        &engine,
        &QQmlApplicationEngine::objectCreated,
        &app,
        [url](QObject *obj, const QUrl &objUrl) {
            if (!obj && url == objUrl)
                QCoreApplication::exit(-1);
        },
        Qt::QueuedConnection);
    engine.load(url);
    return app.exec();
}
