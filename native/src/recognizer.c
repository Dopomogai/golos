// Optional Homebrew acceleration. Run only in the disposable command worker.
// Bind the exact ABI used for this build. No dependency on libwhisper at app launch.
#include <ggml-backend.h>
#include <whisper.h>
#include <dlfcn.h>
#include <stdio.h>
#include <string.h>

#define BIND(lib, fn) __typeof__(&fn) call_##fn = dlsym(lib, #fn); if (!call_##fn) return 2

int golos_recognize(const char *model) {
    void *whisper = dlopen("/opt/homebrew/opt/whisper-cpp/lib/libwhisper.1.9.6.dylib", RTLD_LOCAL | RTLD_NOW);
    if (!whisper) return 2;
    BIND(whisper, whisper_version);
    if (strcmp(call_whisper_version(), "1.9.6") != 0) return 2;
    BIND(whisper, ggml_backend_load_all);
    BIND(whisper, whisper_context_default_params);
    BIND(whisper, whisper_init_from_file_with_params);
    BIND(whisper, whisper_full_default_params);
    BIND(whisper, whisper_full);
    BIND(whisper, whisper_full_n_segments);
    BIND(whisper, whisper_full_get_segment_text);
    BIND(whisper, whisper_free);
    call_ggml_backend_load_all();
    struct whisper_context *ctx = call_whisper_init_from_file_with_params(model, call_whisper_context_default_params());
    if (!ctx) return 2;
    struct whisper_full_params p = call_whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    p.print_special = p.print_realtime = p.print_timestamps = p.print_progress = false;
    p.no_context = p.no_timestamps = true;
    p.greedy.best_of = 1;
    p.temperature_inc = 0;
    p.language = "uk";
    p.initial_prompt = "Голос, готово. Голос, коротше. Голос, скасуй. Голос, відправляй. Голос, надсилай.";
    int n;
    float pcm[96000];
    const char *hints = p.initial_prompt;
    // Negative lengths request verification without suggesting either the name or the action.
    while (fread(&n, sizeof n, 1, stdin) == 1 && n != 0 && n >= -96000 && n <= 96000) {
        p.initial_prompt = n < 0 ? NULL : hints;
        if (n < 0) n = -n;
        if (fread(pcm, sizeof(float), n, stdin) != (size_t)n) break;
        if (call_whisper_full(ctx, p, pcm, n)) break;
        // Multiple segments never form a single command.
        const char *text = call_whisper_full_n_segments(ctx) == 1 ?
            call_whisper_full_get_segment_text(ctx, 0) : "";
        if (!text || strpbrk(text, "\r\n")) text = "";
        if (puts(text) < 0 || fflush(stdout)) break;
    }
    call_whisper_free(ctx);
    return 0;
}
