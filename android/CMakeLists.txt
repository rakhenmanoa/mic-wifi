cmake_minimum_required(VERSION 3.24)

project(mic_wifi_android LANGUAGES CXX)

set(CMAKE_AUTOMOC ON)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

find_package(Qt6 REQUIRED COMPONENTS Core Gui Qml Quick QuickControls2)

# Intégration CXX-Qt (Corrosion) : compile la bibliothèque Rust mic_wifi et
# importe son module QML com.wirelessmic.alarm.
find_package(CxxQt QUIET)
if(NOT CxxQt_FOUND)
    include(FetchContent)
    FetchContent_Declare(
        CxxQt
        GIT_REPOSITORY https://github.com/kdab/cxx-qt-cmake.git
        GIT_TAG 0.10.0
    )
    FetchContent_MakeAvailable(CxxQt)
endif()

# CXX-Qt utilise qmake pour localiser les en-têtes et bibliothèques Qt.
# En compilation croisée Android, Qt::qmake pointe vers l'outil hôte ; on
# prend plutôt le qmake du kit Android pour que les en-têtes cibles
# (ex. QtCore/qjnitypes.h) soient trouvés.
set(QT_ANDROID_QMAKE "")
if(Qt6_DIR)
    get_filename_component(_qt_prefix "${Qt6_DIR}/../../.." ABSOLUTE)
    foreach(_qmake_name qmake6 qmake)
        if(EXISTS "${_qt_prefix}/bin/${_qmake_name}")
            set(QT_ANDROID_QMAKE "${_qt_prefix}/bin/${_qmake_name}")
            break()
        endif()
    endforeach()
endif()
message(STATUS "QMAKE pour CXX-Qt : ${QT_ANDROID_QMAKE}")

set(CXXQT_QMAKE_ARG)
if(QT_ANDROID_QMAKE)
    set(CXXQT_QMAKE_ARG QMAKE "${QT_ANDROID_QMAKE}")
endif()

# Le rcc de l'hôte est compilé avec zstd, mais Qt pour Android n'expose pas
# qt_resourceFeatureZstd : forcer zlib évite un symbole indéfini à l'édition
# de liens.
set(CMAKE_AUTORCC_OPTIONS "--compress-algo" "zlib")

cxx_qt_import_crate(
    MANIFEST_PATH "${CMAKE_CURRENT_SOURCE_DIR}/../Cargo.toml"
    CRATES mic_wifi
    LOCKED
    ${CXXQT_QMAKE_ARG}
    QT_MODULES Qt::Core Qt::Gui Qt::Qml Qt::Quick Qt::QuickControls2
)

cxx_qt_import_qml_module(
    mic_wifi_qml_module
    URI "com.wirelessmic.alarm"
    SOURCE_CRATE mic_wifi
)

# Builds de test uniquement : accepte des options CLI via l'Intent de lancement
# (extra `mic_wifi_args`). Désactivé par défaut, car une application tierce
# pourrait sinon démarrer le micro vers la cible de son choix.
option(MIC_WIFI_ALLOW_INTENT_ARGS "Autorise les options CLI par Intent (test)" OFF)

qt_add_executable(mic_wifi_app "${CMAKE_CURRENT_SOURCE_DIR}/main.cpp")
if(MIC_WIFI_ALLOW_INTENT_ARGS)
    target_compile_definitions(mic_wifi_app PRIVATE MIC_WIFI_ALLOW_INTENT_ARGS)
endif()

target_link_libraries(
    mic_wifi_app
    PRIVATE
        mic_wifi_qml_module
        Qt6::Core
        Qt6::Gui
        Qt6::Qml
        Qt6::Quick
        Qt6::QuickControls2
        OpenSLES
)

# androiddeployqt scanne ce dossier avec qmlimportscanner pour savoir quels
# plugins QML embarquer dans l'APK (QtQuick.Controls, QtQuick.Layouts…). Par
# défaut il scanne le dossier de la cible (android/), qui ne contient aucun
# QML : le plugin QtQuick.Controls n'était alors pas déployé et l'application
# quittait au démarrage avec « module "QtQuick.Controls" plugin … not found ».
get_filename_component(MIC_WIFI_QML_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../qml" ABSOLUTE)

set_target_properties(
    mic_wifi_app
    PROPERTIES
        QT_ANDROID_PACKAGE_SOURCE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../packaging/android/package"
        QT_ANDROID_MIN_SDK_VERSION 28
        QT_QML_ROOT_PATH "${MIC_WIFI_QML_DIR}"
)
