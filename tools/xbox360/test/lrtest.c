/*
 * lrtest — a libretro front end with no window and no sound, to test a core:
 *   lrtest <core.dll> <game> <outdir> <seconds> [shot times in s, comma separated] [opts]
 * opts: state=<s>  save a state at s seconds, load it back 3 s later
 *       key=val    a core option
 * It runs retro_run at 60 Hz, writes outdir\shot_<t>.bmp at each time asked,
 * and prints what it saw (first picture, pictures, sound, messages).
 */
#include <windows.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "libretro.h"

typedef struct {
    void (*init)(void);
    void (*deinit)(void);
    void (*set_environment)(retro_environment_t);
    void (*set_video_refresh)(retro_video_refresh_t);
    void (*set_audio_sample)(retro_audio_sample_t);
    void (*set_audio_sample_batch)(retro_audio_sample_batch_t);
    void (*set_input_poll)(retro_input_poll_t);
    void (*set_input_state)(retro_input_state_t);
    void (*get_system_info)(struct retro_system_info *);
    void (*get_system_av_info)(struct retro_system_av_info *);
    bool (*load_game)(const struct retro_game_info *);
    void (*unload_game)(void);
    void (*run)(void);
    size_t (*serialize_size)(void);
    bool (*serialize)(void *, size_t);
    bool (*unserialize)(const void *, size_t);
} Core;

static Core c;
static char g_save[MAX_PATH], g_sys[MAX_PATH];
static const uint8_t *g_last;
static unsigned g_w, g_h;
static size_t g_pitch;
static uint8_t *g_copy;
static uint64_t g_frames, g_new_frames, g_dupes, g_audio, g_audio_nonzero;
static double g_first_nonblack = -1;
static LARGE_INTEGER g_t0, g_qpf;
static const struct retro_input_descriptor *g_desc;
static int g_ndesc;
static char g_opts[16][2][128];
static int g_nopts;
static unsigned g_press_port;
static unsigned g_language = RETRO_LANGUAGE_PORTUGUESE_BRAZIL;
static int g_press_id = -1;      /* a button held between press times */

static double now_s(void)
{
    LARGE_INTEGER t;
    QueryPerformanceCounter(&t);
    return (double)(t.QuadPart - g_t0.QuadPart) / (double)g_qpf.QuadPart;
}

static void log_cb(enum retro_log_level level, const char *fmt, ...)
{
    va_list ap;
    va_start(ap, fmt);
    printf("[%7.2f] core: ", now_s());
    vprintf(fmt, ap);
    va_end(ap);
}

static bool env(unsigned cmd, void *data)
{
    switch (cmd) {
    case RETRO_ENVIRONMENT_GET_LOG_INTERFACE:
        ((struct retro_log_callback *)data)->log = log_cb;
        return true;
    case RETRO_ENVIRONMENT_GET_CAN_DUPE:
        *(bool *)data = true;
        return true;
    case RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY:
        *(const char **)data = g_save;
        return true;
    case RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY:
        *(const char **)data = g_sys;
        return true;
    case RETRO_ENVIRONMENT_GET_LANGUAGE:
        *(unsigned *)data = g_language;
        return true;
    case RETRO_ENVIRONMENT_SET_PIXEL_FORMAT:
        return *(enum retro_pixel_format *)data == RETRO_PIXEL_FORMAT_XRGB8888;
    case RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION:
        *(unsigned *)data = 2;
        return true;
    case RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2_INTL: {
        const struct retro_core_options_v2_intl *in = data;
        const struct retro_core_options_v2 *o = in->local ? in->local : in->us;
        for (const struct retro_core_option_v2_definition *d = o->definitions; d->key; d++) {
            printf("option %s = %s (%s)\n", d->key, d->default_value, d->desc);
        }
        return true;
    }
    case RETRO_ENVIRONMENT_GET_VARIABLE: {
        struct retro_variable *v = data;
        for (int i = 0; i < g_nopts; i++) {
            if (!strcmp(v->key, g_opts[i][0])) {
                v->value = g_opts[i][1];
                return true;
            }
        }
        return false;
    }
    case RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE:
        *(bool *)data = false;
        return true;
    case RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS: {
        g_desc = data;
        g_ndesc = 0;
        while (g_desc[g_ndesc].description) {
            g_ndesc++;
        }
        printf("input descriptors: %d, port 0:", g_ndesc);
        for (int i = 0; i < g_ndesc; i++) {
            if (g_desc[i].port == 0) {
                printf(" [%u/%u/%u %s]", g_desc[i].device, g_desc[i].index, g_desc[i].id, g_desc[i].description);
            }
        }
        printf("\n");
        return true;
    }
    case RETRO_ENVIRONMENT_SET_MESSAGE:
        printf("[%7.2f] message: %s\n", now_s(), ((const struct retro_message *)data)->msg);
        return true;
    case RETRO_ENVIRONMENT_SET_GEOMETRY: {
        const struct retro_game_geometry *g = data;
        printf("[%7.2f] geometry %ux%u aspect %.3f\n", now_s(), g->base_width, g->base_height, g->aspect_ratio);
        return true;
    }
    case RETRO_ENVIRONMENT_SET_CONTROLLER_INFO:
    case RETRO_ENVIRONMENT_SET_SERIALIZATION_QUIRKS:
        return true;
    default:
        return false;
    }
}

static bool nonblack(const uint8_t *p, unsigned w, unsigned h, size_t pitch)
{
    uint64_t sum = 0;
    for (unsigned y = 0; y < h; y += 7) {
        const uint32_t *row = (const uint32_t *)(p + y * pitch);
        for (unsigned x = 0; x < w; x += 7) {
            const uint32_t v = row[x];
            sum += (v & 0xFF) + ((v >> 8) & 0xFF) + ((v >> 16) & 0xFF);
        }
    }
    return sum > (uint64_t)(w / 7) * (h / 7) * 3 * 4;   /* brighter than near black */
}

static void video(const void *data, unsigned w, unsigned h, size_t pitch)
{
    g_frames++;
    if (!data) {
        g_dupes++;
        return;
    }
    g_new_frames++;
    if (!g_copy || w != g_w || h != g_h) {
        free(g_copy);
        g_copy = malloc((size_t)w * h * 4);
    }
    for (unsigned y = 0; y < h; y++) {
        memcpy(g_copy + (size_t)y * w * 4, (const uint8_t *)data + y * pitch, (size_t)w * 4);
    }
    g_w = w;
    g_h = h;
    g_pitch = (size_t)w * 4;
    g_last = g_copy;
    if (g_first_nonblack < 0 && nonblack(g_copy, w, h, g_pitch)) {
        g_first_nonblack = now_s();
        printf("[%7.2f] first picture that isn't black (%ux%u)\n", g_first_nonblack, w, h);
    }
}

static void audio1(int16_t l, int16_t r)
{
    g_audio++;
}

static size_t audio(const int16_t *d, size_t n)
{
    g_audio += n;
    for (size_t i = 0; i < n * 2; i++) {
        if (d[i] > 64 || d[i] < -64) {
            g_audio_nonzero++;
            break;
        }
    }
    return n;
}

static void poll(void)
{
}

static int16_t input(unsigned port, unsigned device, unsigned index, unsigned id)
{
    if (port == g_press_port && device == RETRO_DEVICE_JOYPAD && (int)id == g_press_id) {
        return 1;
    }
    return 0;
}

static void write_bmp(const char *path)
{
    if (!g_last) {
        printf("no picture for %s\n", path);
        return;
    }
    FILE *f = fopen(path, "wb");
    if (!f) {
        return;
    }
    const uint32_t size = 54 + g_w * g_h * 4;
    uint8_t hd[54] = { 'B', 'M' };
    memcpy(hd + 2, &size, 4);
    *(uint32_t *)(hd + 10) = 54;
    *(uint32_t *)(hd + 14) = 40;
    *(int32_t *)(hd + 18) = (int32_t)g_w;
    *(int32_t *)(hd + 22) = -(int32_t)g_h;
    *(uint16_t *)(hd + 26) = 1;
    *(uint16_t *)(hd + 28) = 32;
    fwrite(hd, 1, 54, f);
    fwrite(g_last, 4, (size_t)g_w * g_h, f);
    fclose(f);
    printf("[%7.2f] wrote %s (%ux%u)\n", now_s(), path, g_w, g_h);
}

#define SYM(n) (*(void **)&c.n = (void *)GetProcAddress(lib, "retro_" #n))

int main(int argc, char **argv)
{
    if (argc < 5) {
        fprintf(stderr, "lrtest <core.dll> <game> <outdir> <seconds> [shots s,s,...] [state=s] [press=id@s] [key=val]\n");
        return 1;
    }
    setvbuf(stdout, NULL, _IONBF, 0);
    QueryPerformanceFrequency(&g_qpf);
    QueryPerformanceCounter(&g_t0);
    const char *outdir = argv[3];
    const double secs = atof(argv[4]);
    double shots[64];
    int nshots = 0;
    double state_at = -1, reset_at = -1, stall_at = -1;
    bool reset_done = false;
    void (*reset)(void) = (void (*)(void))(void *)0;
    double press_at[16];
    int press_id[16], npress = 0;
    unsigned press_port[16] = {0};
    for (int i = 5; i < argc; i++) {
        if (!strncmp(argv[i], "lang=", 5)) {
            g_language = atoi(argv[i]+5);
        } else if (!strncmp(argv[i], "stall=", 6)) {
            stall_at = atof(argv[i] + 6);
        } else if (!strncmp(argv[i], "reset=", 6)) {
            reset_at = atof(argv[i] + 6);
        } else if (!strncmp(argv[i], "state=", 6)) {
            state_at = atof(argv[i] + 6);
        } else if ((!strncmp(argv[i], "press=", 6) || !strncmp(argv[i], "press2=", 7)) && npress < 16) {
            press_port[npress] = argv[i][5] == '2';
            press_id[npress] = atoi(argv[i] + 6 + press_port[npress]);
            const char *at = strchr(argv[i], '@');
            press_at[npress++] = at ? atof(at + 1) : 0;
        } else if (strchr(argv[i], '=') && g_nopts < 16) {
            const char *eq = strchr(argv[i], '=');
            snprintf(g_opts[g_nopts][0], 128, "%.*s", (int)(eq - argv[i]), argv[i]);
            snprintf(g_opts[g_nopts][1], 128, "%s", eq + 1);
            g_nopts++;
        } else {
            char *s = argv[i];
            while (*s && nshots < 64) {
                shots[nshots++] = atof(s);
                s = strchr(s, ',');
                if (!s) {
                    break;
                }
                s++;
            }
        }
    }
    snprintf(g_save, sizeof(g_save), "%s\\save", outdir);
    snprintf(g_sys, sizeof(g_sys), "%s\\system", outdir);
    CreateDirectoryA(outdir, NULL);
    CreateDirectoryA(g_save, NULL);
    CreateDirectoryA(g_sys, NULL);

    HMODULE lib = LoadLibraryA(argv[1]);
    void (*pause_core)(bool) = lib ? (void *)GetProcAddress(lib, "fliperama_xbox360_set_paused") : NULL;
    if (!lib) {
        fprintf(stderr, "can't load %s (%lu)\n", argv[1], GetLastError());
        return 1;
    }
    SYM(init);
    SYM(deinit);
    SYM(set_environment);
    SYM(set_video_refresh);
    SYM(set_audio_sample);
    SYM(set_audio_sample_batch);
    SYM(set_input_poll);
    SYM(set_input_state);
    SYM(get_system_info);
    SYM(get_system_av_info);
    SYM(load_game);
    SYM(unload_game);
    SYM(run);
    SYM(serialize_size);
    SYM(serialize);
    SYM(unserialize);
    *(void **)&reset = (void *)GetProcAddress(lib, "retro_reset");
    c.set_environment(env);
    c.init();
    c.set_video_refresh(video);
    c.set_audio_sample(audio1);
    c.set_audio_sample_batch(audio);
    c.set_input_poll(poll);
    c.set_input_state(input);
    struct retro_system_info si;
    c.get_system_info(&si);
    printf("core: %s %s, extensions %s\n", si.library_name, si.library_version, si.valid_extensions);
    char utf8_path[4096];
    wchar_t wide_path[4096];
    if (!MultiByteToWideChar(CP_ACP, 0, argv[2], -1, wide_path, 4096)) return 2;
    if (!WideCharToMultiByte(CP_UTF8, 0, wide_path, -1, utf8_path, sizeof(utf8_path), NULL, NULL)) return 2;
    struct retro_game_info gi = { utf8_path, NULL, 0, NULL };
    const double tl0 = now_s();
    if (!c.load_game(&gi)) {
        printf("load_game failed\n");
        return 2;
    }
    printf("[%7.2f] load_game took %.3f s\n", now_s(), now_s() - tl0);
    struct retro_system_av_info av;
    c.get_system_av_info(&av);
    printf("av: %ux%u (max %ux%u) aspect %.3f, %.2f fps, %.0f Hz\n", av.geometry.base_width,
           av.geometry.base_height, av.geometry.max_width, av.geometry.max_height, av.geometry.aspect_ratio,
           av.timing.fps, av.timing.sample_rate);
    timeBeginPeriod(1);
    int shot_i = 0;
    bool state_done = false, state_loaded = false;
    void *state = NULL;
    size_t state_size = 0;
    double next = now_s();
    const double t_start = now_s();
    uint64_t last_report = 0;
    while (now_s() - t_start < secs) {
        const double t = now_s() - t_start;
        g_press_id = -1;
        for (int i = 0; i < npress; i++) {
            if (t >= press_at[i] && t < press_at[i] + 0.25) {
                g_press_id = press_id[i];
                g_press_port = press_port[i];
            }
        }
        c.run();
        if (shot_i < nshots && t >= shots[shot_i]) {
            char p[MAX_PATH];
            snprintf(p, sizeof(p), "%s\\shot_%03d.bmp", outdir, (int)shots[shot_i]);
            write_bmp(p);
            shot_i++;
        }
        if (stall_at >= 0 && t >= stall_at) {
            stall_at = -1;
            const uint64_t a0 = g_audio, f0 = g_new_frames;
            printf("[%7.2f] stalling 3 s (no retro_run)\n", now_s());
            if (pause_core) pause_core(true);
            Sleep(3000);
            if (pause_core) pause_core(false);
            next = now_s();
            for (int k = 0; k < 30; k++) {
                c.run();
                Sleep(16);
            }
            printf("[%7.2f] after the stall: 30 runs gave %llu new pictures, %llu audio frames\n", now_s(),
                   (unsigned long long)(g_new_frames - f0), (unsigned long long)(g_audio - a0));
        }
        if (reset_at >= 0 && !reset_done && t >= reset_at) {
            reset_done = true;
            const double r0 = now_s();
            reset();
            printf("[%7.2f] reset (%.2f s)\n", now_s(), now_s() - r0);
        }
        if (state_at >= 0 && !state_done && t >= state_at) {
            state_done = true;
            const double s0 = now_s();
            state_size = c.serialize_size();
            state = state_size ? malloc(state_size) : NULL;
            const bool ok = state && c.serialize(state, state_size);
            printf("[%7.2f] serialize: size %zu, %s (%.2f s)\n", now_s(), state_size, ok ? "ok" : "FAILED",
                   now_s() - s0);
            char p[MAX_PATH];
            snprintf(p, sizeof(p), "%s\\state_saved.bmp", outdir);
            write_bmp(p);
            if (!ok) {
                state_size = 0;
            }
        }
        if (state_size && !state_loaded && t >= state_at + 3) {
            state_loaded = true;
            const double s0 = now_s();
            const bool ok = c.unserialize(state, state_size);
            printf("[%7.2f] unserialize: %s (%.2f s)\n", now_s(), ok ? "ok" : "FAILED", now_s() - s0);
        }
        if ((uint64_t)t / 5 != last_report) {
            last_report = (uint64_t)t / 5;
            printf("[%7.2f] frames %llu (new %llu, dupes %llu), audio frames %llu (non-silent batches %llu)\n",
                   now_s(), (unsigned long long)g_frames, (unsigned long long)g_new_frames,
                   (unsigned long long)g_dupes, (unsigned long long)g_audio, (unsigned long long)g_audio_nonzero);
        }
        next += 1.0 / 60.0;
        const double left = next - now_s();
        if (left > 0) {
            Sleep((DWORD)(left * 1000));
        } else if (left < -0.1) {
            next = now_s();
        }
    }
    char p[MAX_PATH];
    snprintf(p, sizeof(p), "%s\\shot_end.bmp", outdir);
    write_bmp(p);
    printf("[%7.2f] end: frames %llu (new %llu, dupes %llu), audio frames %llu (non-silent batches %llu), "
           "first picture at %.2f s\n",
           now_s(), (unsigned long long)g_frames, (unsigned long long)g_new_frames, (unsigned long long)g_dupes,
           (unsigned long long)g_audio, (unsigned long long)g_audio_nonzero, g_first_nonblack);
    const double u0 = now_s();
    c.unload_game();
    c.deinit();
    printf("[%7.2f] unload took %.2f s\n", now_s(), now_s() - u0);
    return 0;
}
