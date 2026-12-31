#define FORGE_SD_BUILD_DLL 1
#include "forge_sd_bridge.h"

#include <cstdlib>
#include <cstring>
#include <string>

#include "stable-diffusion.h"

namespace {

char* dup_cstr(const std::string& msg) {
    char* out = static_cast<char*>(std::malloc(msg.size() + 1));
    if (!out) {
        return nullptr;
    }
    std::memcpy(out, msg.c_str(), msg.size() + 1);
    return out;
}

ForgeSdResult make_error(const std::string& msg) {
    ForgeSdResult res{};
    res.error_message = dup_cstr(msg);
    return res;
}

std::string last_sd_error(const char* fallback) {
    const char* err = sd_get_last_error();
    if (err && err[0] != '\0') {
        return std::string(err);
    }
    return std::string(fallback);
}

const char* sample_method_name(int32_t method) {
    switch (method) {
        case 1:
            return "euler";
        case 2:
            return "lcm";
        case 0:
        default:
            return "euler_a";
    }
}

}  // namespace

extern "C" {

FORGE_SD_API uint32_t forge_sd_abi_version(void) {
    return FORGE_SD_ABI_VERSION;
}

FORGE_SD_API const char* forge_sd_backend_info(void) {
    static std::string info;
    if (info.empty()) {
        const char* ver = sd_version();
        const char* commit = sd_commit();
        info = "stable-diffusion.cpp ";
        info += (ver && ver[0]) ? ver : "unknown";
        if (commit && commit[0]) {
            info += " (";
            info += commit;
            info += ")";
        }
        std::string backends;
#if defined(GGML_USE_HEXAGON)
        if (!backends.empty()) backends += "+";
        backends += "hexagon";
#endif
#if defined(SD_USE_VULKAN)
        if (!backends.empty()) backends += "+";
        backends += "vulkan";
#endif
#if defined(SD_USE_OPENCL)
        if (!backends.empty()) backends += "+";
        backends += "opencl";
#endif
#if defined(SD_USE_METAL)
        if (!backends.empty()) backends += "+";
        backends += "metal";
#endif
        if (!backends.empty()) {
            info += " [" + backends + "+cpu]";
        } else {
            info += " [cpu]";
        }
    }
    return info.c_str();
}

FORGE_SD_API ForgeSdResult forge_sd_generate(const ForgeSdGenerateRequest* req) {
    if (!req) {
        return make_error("ForgeSdGenerateRequest pointer was null");
    }
    if (!req->model_path || req->model_path[0] == '\0') {
        return make_error("model_path is required");
    }
    if (!req->prompt || req->prompt[0] == '\0') {
        return make_error("prompt is required");
    }

    sd_ctx_opt_t* ctx_opt = nullptr;
    sd_img_gen_opt_t* img_opt = nullptr;
    sd_ctx_t* ctx = nullptr;
    sd_result_t* result = nullptr;
    ForgeSdResult out{};

    auto fail = [&](const std::string& msg) -> ForgeSdResult {
        if (result) sd_result_free(result);
        if (ctx) sd_ctx_free(ctx);
        if (img_opt) sd_opt_free(img_opt);
        if (ctx_opt) sd_opt_free(ctx_opt);
        return make_error(msg);
    };

    // Suppress noisy console logs from the native library on mobile/desktop.
    sd_set_log_callback(nullptr, nullptr, false);

    ctx_opt = sd_ctx_opt_create();
    if (!ctx_opt) {
        return fail("failed to allocate sd_ctx_opt_t");
    }

    if (sd_opt_set_string(ctx_opt, "model_path", req->model_path) != SD_STATUS_OK) {
        return fail("set model_path failed: " + last_sd_error("invalid model_path"));
    }
    if (req->taesd_path && req->taesd_path[0] != '\0') {
        if (sd_opt_set_string(ctx_opt, "taesd_path", req->taesd_path) != SD_STATUS_OK) {
            return fail("set taesd_path failed: " + last_sd_error("invalid taesd_path"));
        }
    }
    if (req->n_threads > 0) {
        if (sd_opt_set_int(ctx_opt, "n_threads", req->n_threads) != SD_STATUS_OK) {
            return fail("set n_threads failed: " + last_sd_error("invalid n_threads"));
        }
    }

    // Mobile RAM optimization: release CLIP/UNet/VAE weights right after each stage completes
    // and memory-map weights directly from flash/disk rather than copying into anonymous RAM.
    (void)sd_opt_set_bool(ctx_opt, "run_once", true);
    (void)sd_opt_set_bool(ctx_opt, "enable_mmap", true);

    if (sd_ctx_create(ctx_opt, &ctx) != SD_STATUS_OK || !ctx) {
        return fail("sd_ctx_create failed: " + last_sd_error("could not create SD context"));
    }
    sd_opt_free(ctx_opt);
    ctx_opt = nullptr;

    img_opt = sd_img_gen_opt_create();
    if (!img_opt) {
        return fail("failed to allocate sd_img_gen_opt_t");
    }

    if (sd_opt_set_string(img_opt, "prompt", req->prompt) != SD_STATUS_OK) {
        return fail("set prompt failed: " + last_sd_error("invalid prompt"));
    }
    if (req->negative_prompt && req->negative_prompt[0] != '\0') {
        if (sd_opt_set_string(img_opt, "negative_prompt", req->negative_prompt) != SD_STATUS_OK) {
            return fail("set negative_prompt failed: " + last_sd_error("invalid negative_prompt"));
        }
    }
    if (sd_opt_set_int(img_opt, "width", req->width) != SD_STATUS_OK ||
        sd_opt_set_int(img_opt, "height", req->height) != SD_STATUS_OK ||
        sd_opt_set_int(img_opt, "seed", req->seed) != SD_STATUS_OK ||
        sd_opt_set_int(img_opt, "sample.steps", req->steps) != SD_STATUS_OK ||
        sd_opt_set_float(img_opt, "sample.guidance.txt_cfg", static_cast<double>(req->cfg_scale)) !=
            SD_STATUS_OK ||
        sd_opt_set_string(img_opt, "sample.method", sample_method_name(req->sample_method)) !=
            SD_STATUS_OK ||
        sd_opt_set_bool(img_opt, "vae_tiling.enabled", req->vae_tiling != 0) != SD_STATUS_OK) {
        return fail("configuring generation options failed: " +
                    last_sd_error("invalid generation parameter"));
    }

    if (sd_generate_image(ctx, img_opt, &result) != SD_STATUS_OK || !result) {
        return fail("sd_generate_image failed: " + last_sd_error("image generation error"));
    }

    const size_t count = sd_result_get_image_count(result);
    if (count == 0) {
        return fail("stable-diffusion.cpp produced zero images");
    }

    const sd_tensor_t* img = sd_result_get_image(result, 0);
    if (!img) {
        return fail("sd_result_get_image(0) returned null");
    }
    if (sd_tensor_type(img) != SD_TENSOR_U8 || sd_tensor_rank(img) != 3) {
        return fail("unexpected output tensor type or rank (expected U8 [C, W, H])");
    }

    const int64_t channels = sd_tensor_dim(img, 0);
    const int64_t width = sd_tensor_dim(img, 1);
    const int64_t height = sd_tensor_dim(img, 2);
    const size_t byte_size = sd_tensor_byte_size(img);
    const void* src_data = sd_tensor_data(img);

    if (channels <= 0 || width <= 0 || height <= 0 || !src_data || byte_size == 0) {
        return fail("generated image tensor was empty");
    }

    uint8_t* copied = static_cast<uint8_t*>(std::malloc(byte_size));
    if (!copied) {
        return fail("out of memory copying generated pixel buffer");
    }
    std::memcpy(copied, src_data, byte_size);

    out.width = static_cast<uint32_t>(width);
    out.height = static_cast<uint32_t>(height);
    out.channels = static_cast<uint32_t>(channels);
    out.data = copied;
    out.error_message = nullptr;

    sd_result_free(result);
    sd_ctx_free(ctx);
    sd_opt_free(img_opt);
    return out;
}

FORGE_SD_API void forge_sd_free_result(ForgeSdResult result) {
    if (result.data) {
        std::free(result.data);
    }
    if (result.error_message) {
        std::free(result.error_message);
    }
}

}  // extern "C"
