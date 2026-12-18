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

cxx_qt_import_crate(
    MANIFEST_PATH "${CMAKE_CURRENT_SOURCE_DIR}/../Cargo.toml"
    CRATES wireless-mic-alarm
    LOCKED
    QT_MODULES Qt::Core Qt::Gui Qt::Qml Qt::Quick Qt::QuickControls2
)

cxx_qt_import_qml_module(
    mic_wifi_qml_module
    URI "com.wirelessmic.alarm"
    SOURCE_CRATE mic_wifi
)

qt_add_executable(mic_wifi_app "${CMAKE_CURRENT_SOURCE_DIR}/main.cpp")

target_link_libraries(
    mic_wifi_app
    PRIVATE
        mic_wifi_qml_module
        Qt6::Core
        Qt6::Gui
        Qt6::Qml
        Qt6::Quick
        Qt6::QuickControls2
)

set_target_properties(
    mic_wifi_app
    PROPERTIES
        QT_ANDROID_PACKAGE_SOURCE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../packaging/android/package"
        QT_ANDROID_MIN_SDK_VERSION 28
)
