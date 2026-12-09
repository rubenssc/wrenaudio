cmake_minimum_required(VERSION 3.22.1)
project(wrenaudio_native LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
include(FetchContent)

set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(OPUS_BUILD_TESTING OFF CACHE BOOL "" FORCE)
set(OPUS_BUILD_PROGRAMS OFF CACHE BOOL "" FORCE)
set(OPUS_BUILD_SHARED_LIBRARY OFF CACHE BOOL "" FORCE)
set(OPUS_INSTALL_PKG_CONFIG_MODULE OFF CACHE BOOL "" FORCE)
set(OPUS_INSTALL_CMAKE_CONFIG_MODULE OFF CACHE BOOL "" FORCE)
set(OPUS_FIXED_POINT OFF CACHE BOOL "" FORCE)
set(OPUS_DRED OFF CACHE BOOL "" FORCE)
set(OPUS_OSCE OFF CACHE BOOL "" FORCE)
set(OPUS_CUSTOM_MODES OFF CACHE BOOL "" FORCE)

FetchContent_Declare(oboe
    URL https://github.com/google/oboe/archive/refs/tags/1.9.3.tar.gz
    URL_HASH SHA256=9d2486b74bd396d9d9112625077d5eb656fd6942392dc25ebf222b184ff4eb61
)
FetchContent_Declare(libopus
    URL https://downloads.xiph.org/releases/opus/opus-1.5.2.tar.gz
    URL_HASH SHA256=65c1d2f78b9f2fb20082c38cbe47c951ad5839345876e46941612ee87f9a7ce1
)
FetchContent_MakeAvailable(oboe libopus)

add_library(wrenaudio_native SHARED audio_engine.cpp jni_bridge.cpp)
target_compile_options(opus PRIVATE -O2 -ffunction-sections -fdata-sections -fvisibility=hidden)
foreach(target IN ITEMS oboe wrenaudio_native)
    target_compile_options(${target} PRIVATE
        -ffunction-sections
        -fdata-sections
        -fvisibility=hidden
        -fvisibility-inlines-hidden
        -fno-exceptions
        -fno-rtti
        $<$<NOT:$<CONFIG:Debug>>:-Os>
        $<$<NOT:$<CONFIG:Debug>>:-flto=thin>
    )
endforeach()
target_link_options(wrenaudio_native PRIVATE
    -Wl,--gc-sections
    -Wl,--icf=safe
    -Wl,--exclude-libs,ALL
    -Wl,-z,max-page-size=16384
    $<$<NOT:$<CONFIG:Debug>>:-flto=thin>
)
target_link_libraries(wrenaudio_native PRIVATE oboe opus log android OpenSLES)
