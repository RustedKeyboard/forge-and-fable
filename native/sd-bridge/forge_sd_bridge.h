#ifndef FORGE_SD_BRIDGE_H
#define FORGE_SD_BRIDGE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#if defined(_WIN32)
#  if defined(FORGE_SD_BUILD_DLL)
#    define FORGE_SD_API __declspec(dllexport)
#  else
#    define FORGE_SD_API __declspec(dllimport)
#  endif
#else
#  define FORGE_SD_API __attribute__((visibility("default")))
#endif

#define FORGE_SD_ABI_VERSION 1u

typedef struct ForgeSdGenerateRequest {
    const char* model_path;      /* Required: .gguf or .safetensors single-file diffusion checkpoint */
    const char* taesd_path;      /* Optional (NULL or empty): taesd_decoder.safetensors for fast VAE decode */
    const char* prompt;          /* Required: positive scene prompt */
    const char* negative_prompt; /* Optional (NULL or empty): negative prompt */
    int32_t width;               /* 256..1536, multiple of 64 */
    int32_t height;              /* 256..1536, multiple of 64 */
    int32_t steps;               /* 1..60 (1..4 recommended for SD-Turbo / SDXS) */
    float cfg_scale;             /* 0.0..20.0 (1.0 for SD-Turbo, 0.0 for SDXS) */
    int64_t seed;                /* >= 0 deterministic seed, or < 0 for random */
    int32_t n_threads;           /* <= 0 for auto */
    int32_t vae_tiling;          /* 1 = enable tiled VAE decode to cut peak RAM */
    int32_t sample_method;       /* 0 = euler_a, 1 = euler, 2 = lcm */
} ForgeSdGenerateRequest;

typedef struct ForgeSdResult {
    uint32_t width;
    uint32_t height;
    uint32_t channels;   /* 3 (RGB) */
    uint8_t* data;       /* Heap-allocated pixel buffer (width * height * channels), NULL on error */
    char* error_message; /* Heap-allocated UTF-8 NUL-terminated error message, NULL on success */
} ForgeSdResult;

FORGE_SD_API uint32_t forge_sd_abi_version(void);
FORGE_SD_API const char* forge_sd_backend_info(void);
FORGE_SD_API ForgeSdResult forge_sd_generate(const ForgeSdGenerateRequest* req);
FORGE_SD_API void forge_sd_free_result(ForgeSdResult result);

#ifdef __cplusplus
}
#endif

#endif /* FORGE_SD_BRIDGE_H */
