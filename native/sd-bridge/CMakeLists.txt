cmake_minimum_required(VERSION 3.20)
project(forge_sd LANGUAGES C CXX)

set(CMAKE_C_STANDARD 11)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

# Hide all symbols by default so static ggml / stable-diffusion internals can NEVER collide
# with llama-cpp-2's ggml symbols in the host Forge & Fable binary.
set(CMAKE_C_VISIBILITY_PRESET hidden)
set(CMAKE_CXX_VISIBILITY_PRESET hidden)
set(CMAKE_VISIBILITY_INLINES_HIDDEN ON)

set(FORGE_SD_UPSTREAM_DIR
    "${CMAKE_CURRENT_SOURCE_DIR}/third_party/stable-diffusion.cpp"
    CACHE PATH "Path to stable-diffusion.cpp checkout")

if(NOT EXISTS "${FORGE_SD_UPSTREAM_DIR}/CMakeLists.txt")
    message(FATAL_ERROR
        "stable-diffusion.cpp not found at '${FORGE_SD_UPSTREAM_DIR}'.\n"
        "Run scripts/build-sd-bridge.ps1 or clone https://github.com/leejet/stable-diffusion.cpp.git there.")
endif()

# Minimal static build of stable-diffusion.cpp + its private ggml copy.
set(SD_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(SD_BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(SD_BUILD_SHARED_GGML_LIB OFF CACHE BOOL "" FORCE)
set(SD_BUILD_PCH OFF CACHE BOOL "" FORCE)
set(SD_OPENSSL OFF CACHE BOOL "" FORCE)
set(SD_WEBP OFF CACHE BOOL "" FORCE)
set(SD_WEBM OFF CACHE BOOL "" FORCE)
set(SD_OPUS OFF CACHE BOOL "" FORCE)
set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(GGML_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(GGML_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(GGML_OPENMP OFF CACHE BOOL "" FORCE)

add_subdirectory("${FORGE_SD_UPSTREAM_DIR}" "${CMAKE_CURRENT_BINARY_DIR}/sd_upstream" EXCLUDE_FROM_ALL)

add_library(forge_sd SHARED
    "${CMAKE_CURRENT_SOURCE_DIR}/forge_sd_bridge.cpp"
    "${CMAKE_CURRENT_SOURCE_DIR}/forge_sd_bridge.h"
)

target_include_directories(forge_sd PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${FORGE_SD_UPSTREAM_DIR}/include"
)

target_link_libraries(forge_sd PRIVATE stable-diffusion)
target_compile_definitions(forge_sd PRIVATE FORGE_SD_BUILD_DLL=1)
if(GGML_HEXAGON)
    target_compile_definitions(forge_sd PRIVATE GGML_USE_HEXAGON=1)
endif()
if(SD_VULKAN)
    target_compile_definitions(forge_sd PRIVATE SD_USE_VULKAN=1)
endif()
if(SD_OPENCL)
    target_compile_definitions(forge_sd PRIVATE SD_USE_OPENCL=1)
endif()
if(SD_METAL)
    target_compile_definitions(forge_sd PRIVATE SD_USE_METAL=1)
endif()

if(ANDROID)
    # Keep only the 4 public C ABI symbols exported and strip internal ggml/SD symbols.
    target_link_options(forge_sd PRIVATE
        "-Wl,--version-script=${CMAKE_CURRENT_SOURCE_DIR}/forge_sd.map"
        "-Wl,--exclude-libs,ALL"
        "-Wl,--gc-sections"
    )
    target_link_libraries(forge_sd PRIVATE log android)
elseif(UNIX AND NOT APPLE)
    target_link_options(forge_sd PRIVATE
        "-Wl,--version-script=${CMAKE_CURRENT_SOURCE_DIR}/forge_sd.map"
        "-Wl,--exclude-libs,ALL"
        "-Wl,--gc-sections"
    )
elseif(WIN32)
    # Ensure MSVC / MinGW produces `forge_sd.dll` without a `lib` prefix.
    set_target_properties(forge_sd PROPERTIES PREFIX "")
endif()

set_target_properties(forge_sd PROPERTIES
    OUTPUT_NAME "forge_sd"
    C_VISIBILITY_PRESET hidden
    CXX_VISIBILITY_PRESET hidden
    VISIBILITY_INLINES_HIDDEN ON
)
