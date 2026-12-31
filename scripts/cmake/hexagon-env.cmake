# Bridges HEXAGON_SDK_ROOT / HEXAGON_TOOLS_ROOT / PREBUILT_LIB_DIR into CMake
# cache entries for crates (such as llama-cpp-sys-2) that forward CMAKE_* and
# GGML_* environment variables into upstream llama.cpp's CMake build.
if (NOT HEXAGON_SDK_ROOT AND DEFINED ENV{HEXAGON_SDK_ROOT})
    set(HEXAGON_SDK_ROOT "$ENV{HEXAGON_SDK_ROOT}" CACHE PATH "Qualcomm Hexagon SDK root")
endif()

if (NOT HEXAGON_TOOLS_ROOT AND DEFINED ENV{HEXAGON_TOOLS_ROOT})
    set(HEXAGON_TOOLS_ROOT "$ENV{HEXAGON_TOOLS_ROOT}" CACHE PATH "Qualcomm Hexagon Tools root")
endif()

# Qualcomm Hexagon SDK's hexagon_fun.cmake passes unquoted ${PREBUILT_LIB_DIR}
# to string(FIND ...), which fails CMake configuration unless PREBUILT_LIB_DIR
# is defined on the host build (matching upstream llama.cpp's CMakeUserPresets).
if (NOT PREBUILT_LIB_DIR)
    if (DEFINED ENV{PREBUILT_LIB_DIR} AND NOT "$ENV{PREBUILT_LIB_DIR}" STREQUAL "")
        set(PREBUILT_LIB_DIR "$ENV{PREBUILT_LIB_DIR}" CACHE STRING "Qualcomm Hexagon SDK prebuilt lib dir")
    elseif (ANDROID OR CMAKE_SYSTEM_NAME STREQUAL "Android")
        set(PREBUILT_LIB_DIR "android_aarch64" CACHE STRING "Qualcomm Hexagon SDK prebuilt lib dir")
    elseif (CMAKE_SYSTEM_NAME STREQUAL "Windows")
        set(PREBUILT_LIB_DIR "windows_aarch64" CACHE STRING "Qualcomm Hexagon SDK prebuilt lib dir")
    elseif (CMAKE_SYSTEM_NAME STREQUAL "Linux")
        set(PREBUILT_LIB_DIR "linux_aarch64" CACHE STRING "Qualcomm Hexagon SDK prebuilt lib dir")
    endif()
endif()
