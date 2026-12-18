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
extern "C" void mic_wifi_cli_init_with(const char *args);
extern "C" void mic_wifi_set_android_context(void *java_vm, void *context);

namespace {

// Classe Java du service de premier plan (packaging/android/package/src).
constexpr const char *kServiceClass = "com/wirelessmic/alarm/MicWifiService";

// Contexte Application conservé pour toute la vie du processus : `ndk_context`
// (donc CPAL/Oboe) en garde le pointeur, il ne doit jamais être libéré. Une
// QJniObject locale détruirait sa référence globale JNI à la fin du bloc et
// laisserait un pointeur invalide, fatal au premier accès audio.
QJniObject *applicationContext = nullptr;

// Une exception Java en attente ferait avorter le prochain appel JNI.
void clearJniExceptions()
{
    QJniEnvironment env;
    env.checkAndClearExceptions();
}

void requestNotificationPermission()
{
    const QJniObject context = QNativeInterface::QAndroidApplication::context();
    if (!context.isValid())
        return;
    QJniObject::callStaticMethod<void>(
        kServiceClass,
        "requestNotificationPermission",
        "(Landroid/content/Context;)V",
        context.object());
    clearJniExceptions();
}

// Les journaux de mesure de latence (CSV) vont dans le dossier de fichiers
// externe propre à l'application : `temp_dir()` vaut /data/local/tmp sur
// Android, où une application ne peut pas écrire. Le côté Rust lit
// XDG_STATE_HOME ; ce dossier est lisible avec `adb pull`.
void configureDataDirectory()
{
    const QJniObject context = QNativeInterface::QAndroidApplication::context();
    if (!context.isValid())
        return;
    const QJniObject path = QJniObject::callStaticObjectMethod(
        kServiceClass,
        "externalFilesPath",
        "(Landroid/content/Context;)Ljava/lang/String;",
        context.object());
    clearJniExceptions();
    if (path.isValid())
        qputenv("XDG_STATE_HOME", path.toString().toUtf8());
}

#ifdef MIC_WIFI_ALLOW_INTENT_ARGS
// Options de ligne de commande passées par l'Intent de lancement :
//   adb shell am start -n ... --es mic_wifi_args "--target 10.0.2.2 --start-emitter"
// Réservé aux builds de test : sinon n'importe quelle application pourrait
// lancer le micro vers une cible de son choix.
QByteArray intentArguments()
{
    const QJniObject activity = QNativeInterface::QAndroidApplication::context();
    if (!activity.isValid())
        return {};
    const QJniObject intent =
        activity.callObjectMethod("getIntent", "()Landroid/content/Intent;");
    clearJniExceptions();
    if (!intent.isValid())
        return {};
    const QJniObject key = QJniObject::fromString(QStringLiteral("mic_wifi_args"));
    const QJniObject value = intent.callObjectMethod(
        "getStringExtra", "(Ljava/lang/String;)Ljava/lang/String;", key.object());
    clearJniExceptions();
    return value.isValid() ? value.toString().toUtf8() : QByteArray();
}
#endif

} // namespace

// Appelée par le moteur Rust (src/platform.rs) quand le micro ou le récepteur
// démarre ou s'arrête : le service de premier plan garde le processus actif,
// l'audio capturé/lu et le Wi-Fi réveillés écran éteint.
extern "C" void mic_wifi_android_set_active(bool microphone, bool speaker)
{
    const QJniObject context = QNativeInterface::QAndroidApplication::context();
    if (!context.isValid())
        return;
    if (microphone || speaker) {
        QJniObject::callStaticMethod<void>(
            kServiceClass,
            "start",
            "(Landroid/content/Context;ZZ)V",
            context.object(),
            jboolean(microphone),
            jboolean(speaker));
    } else {
        QJniObject::callStaticMethod<void>(
            kServiceClass, "stop", "(Landroid/content/Context;)V", context.object());
    }
    clearJniExceptions();
}

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("mic-wifi"));
    app.setApplicationDisplayName(QStringLiteral("Micro Karaoké Sans Fil & Alarme"));

    // CPAL (backend Oboe) lit le JavaVM et le Context via ndk_context.
    QJniEnvironment jni;
    if (jni.isValid()) {
        const QJniObject activity = QNativeInterface::QAndroidApplication::context();
        if (activity.isValid()) {
            applicationContext = new QJniObject(
                activity.callObjectMethod("getApplicationContext", "()Landroid/content/Context;"));
            mic_wifi_set_android_context(QJniEnvironment::javaVM(), applicationContext->object());
        }
    }
    configureDataDirectory();

    // Le service de premier plan ne doit pas survivre à l'application.
    QObject::connect(&app, &QCoreApplication::aboutToQuit, &app, []() {
        mic_wifi_android_set_active(false, false);
    });

    // Android exige une autorisation à l'exécution pour RECORD_AUDIO. La
    // permission de notification (Android 13+) est demandée ensuite, pas en
    // parallèle : deux demandes simultanées s'annulent mutuellement.
    QMicrophonePermission microphonePermission;
    app.requestPermission(microphonePermission, [](const QPermission &permission) {
        if (permission.status() != Qt::PermissionStatus::Granted)
            std::fprintf(stderr, "mic-wifi: permission micro refusée\n");
        requestNotificationPermission();
    });

    // Les options ne s'installent qu'une fois (OnceLock côté Rust) : on choisit
    // donc la source avant d'appeler, au lieu d'installer les défauts d'abord.
#ifdef MIC_WIFI_ALLOW_INTENT_ARGS
    const QByteArray intentArgs = intentArguments();
    if (!intentArgs.isEmpty())
        mic_wifi_cli_init_with(intentArgs.constData());
    else
#endif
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
