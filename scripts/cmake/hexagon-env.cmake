# Bridges HEXAGON_SDK_ROOT / HEXAGON_TOOLS_ROOT environment variables into
# CMake cache entries for crates (such as llama-cpp-sys-2) that forward CMAKE_*
# and GGML_* environment variables into upstream llama.cpp's CMake build.
if (NOT HEXAGON_SDK_ROOT AND DEFINED ENV{HEXAGON_SDK_ROOT})
    set(HEXAGON_SDK_ROOT "$ENV{HEXAGON_SDK_ROOT}" CACHE PATH "Qualcomm Hexagon SDK root")
endif()

if (NOT HEXAGON_TOOLS_ROOT AND DEFINED ENV{HEXAGON_TOOLS_ROOT})
    set(HEXAGON_TOOLS_ROOT "$ENV{HEXAGON_TOOLS_ROOT}" CACHE PATH "Qualcomm Hexagon Tools root")
endif()
