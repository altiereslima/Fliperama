/*
 * xbox360_libretro — a libretro core for the Xbox 360, on Xenia Edge
 * (https://github.com/has207/xenia-edge).
 *
 * Xenia isn't made to run inside another program (its guest memory at fixed
 * addresses, its own window and threads, no clean stop), so this DLL runs no
 * emulation itself: it carries xenia_lr.exe (Xenia's libretro run, resource
 * XENIAEXE), writes it out once to %LOCALAPPDATA%\xbox360_libretro and runs
 * the game there with no window and no sound device of its own, through a
 * shared block (xenia src/xenia/lr/lr_shm.h): the guest output read back
 * from its GPU, its sound mixed to 48 kHz stereo, the controllers. The run
 * is in a job object that ends with the front end's process.
 *
 * Saves, profiles, content and the log live in the
 * front end's save folder, xbox360\ inside it. No BIOS or firmware.
 */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#include "libretro.h"
#include "xenia/lr/lr_shm.h"

#define CORE_NAME "Xbox 360 (Xenia Edge)"
#ifndef CORE_VERSION
#define CORE_VERSION "edge-lr2"
#endif

/* XINPUT_GAMEPAD_* */
#define PAD_DPAD_UP 0x0001
#define PAD_DPAD_DOWN 0x0002
#define PAD_DPAD_LEFT 0x0004
#define PAD_DPAD_RIGHT 0x0008
#define PAD_START 0x0010
#define PAD_BACK 0x0020
#define PAD_LTHUMB 0x0040
#define PAD_RTHUMB 0x0080
#define PAD_LB 0x0100
#define PAD_RB 0x0200
#define PAD_A 0x1000
#define PAD_B 0x2000
#define PAD_X 0x4000
#define PAD_Y 0x8000
enum { AN_LT = 6, AN_RT = 7 };

static retro_environment_t env_cb;
static retro_video_refresh_t video_cb;
static retro_audio_sample_t audio_cb;
static retro_audio_sample_batch_t audio_batch_cb;
static retro_input_poll_t input_poll_cb;
static retro_input_state_t input_state_cb;
static retro_log_printf_t log_cb;
static struct retro_rumble_interface rumble;
static bool have_rumble;

static struct {
    HANDLE map, ev, job, proc;
    LrShm *sh;
    char token[64];
    bool ended;             /* the run is gone for good */
    bool told_error;
    /* the picture shown */
    uint8_t *frame;
    uint32_t fw, fh;
    float aspect;
    int64_t pictures_seen;
    bool have_frame;
    uint32_t geom_w, geom_h;
    float geom_aspect;
    bool can_dupe;
    /* settings */
    unsigned pads;          /* controllers plugged in (1-4) */
    unsigned port_device[4];
    uint16_t rumble_sent[4][2];
    wchar_t exe[MAX_PATH * 2];
    wchar_t work[MAX_PATH * 2];
    wchar_t data[MAX_PATH * 4];
    wchar_t game[MAX_PATH * 4];
} g;

static void lr_log(enum retro_log_level lvl, const char *fmt, ...)
{
    char buf[1024];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(buf, sizeof(buf), fmt, ap);
    va_end(ap);
    if (log_cb) {
        log_cb(lvl, "[xbox360] %s\n", buf);
    } else {
        fprintf(stderr, "[xbox360] %s\n", buf);
    }
}

static void notify(const char *msg, unsigned frames)
{
    struct retro_message m = { msg, frames };
    if (env_cb) {
        env_cb(RETRO_ENVIRONMENT_SET_MESSAGE, &m);
    }
}

/* ------------------------------------------------------------ input */

static const struct retro_input_descriptor k_desc_pt[] = {
#define PORT_DESC(p)                                                                                              \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_B, "A" },                                                  \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_A, "B" },                                                  \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_Y, "X" },                                                  \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_X, "Y" },                                                  \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_L, "LB" },                                             \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_R, "RB" },                                              \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_L2, "LT (gatilho esquerdo)" },                                  \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_R2, "RT (gatilho direito)" },                                   \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_L3, "Clique do analógico esquerdo" },                      \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_R3, "Clique do analógico direito" },                       \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_SELECT, "Back" },                                          \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_START, "Start" },                                          \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_UP, "Direcional para cima" },                              \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_DOWN, "Direcional para baixo" },                           \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_LEFT, "Direcional para a esquerda" },                      \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_RIGHT, "Direcional para a direita" },                      \
    { p, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_LEFT, RETRO_DEVICE_ID_ANALOG_X, "Analógico esquerdo X" },  \
    { p, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_LEFT, RETRO_DEVICE_ID_ANALOG_Y, "Analógico esquerdo Y" },  \
    { p, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_RIGHT, RETRO_DEVICE_ID_ANALOG_X, "Analógico direito X" },  \
    { p, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_RIGHT, RETRO_DEVICE_ID_ANALOG_Y, "Analógico direito Y" },
    PORT_DESC(0) PORT_DESC(1) PORT_DESC(2) PORT_DESC(3)
#undef PORT_DESC
    { 0, 0, 0, 0, NULL },
};

static const struct retro_input_descriptor k_desc_es[] = {
#define PORT_DESC(p) \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_B, "A" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_A, "B" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_Y, "X" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_X, "Y" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_L, "LB" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_R, "RB" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_L2, "LT (gatillo izquierdo)" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_R2, "RT (gatillo derecho)" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_L3, "Pulsar stick izquierdo" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_R3, "Pulsar stick derecho" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_SELECT, "Back" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_START, "Start" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_UP, "Cruceta arriba" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_DOWN, "Cruceta abajo" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_LEFT, "Cruceta izquierda" }, \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_RIGHT, "Cruceta derecha" }, \
    { p, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_LEFT, RETRO_DEVICE_ID_ANALOG_X, "Stick izquierdo X" }, \
    { p, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_LEFT, RETRO_DEVICE_ID_ANALOG_Y, "Stick izquierdo Y" }, \
    { p, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_RIGHT, RETRO_DEVICE_ID_ANALOG_X, "Stick derecho X" }, \
    { p, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_RIGHT, RETRO_DEVICE_ID_ANALOG_Y, "Stick derecho Y" },
    PORT_DESC(0) PORT_DESC(1) PORT_DESC(2) PORT_DESC(3)
#undef PORT_DESC
    { 0, 0, 0, 0, NULL },
};

static const struct retro_input_descriptor k_desc_en[] = {
#define PORT_DESC(p)                                                                                              \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_B, "A" },                                                  \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_A, "B" },                                                  \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_Y, "X" },                                                  \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_X, "Y" },                                                  \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_L, "LB" },                                              \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_R, "RB" },                                              \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_L2, "LT" },                                      \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_R2, "RT" },                                     \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_L3, "Left Thumb" },                                        \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_R3, "Right Thumb" },                                       \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_SELECT, "Back" },                                          \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_START, "Start" },                                          \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_UP, "D-Pad Up" },                                          \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_DOWN, "D-Pad Down" },                                      \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_LEFT, "D-Pad Left" },                                      \
    { p, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_RIGHT, "D-Pad Right" },                                    \
    { p, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_LEFT, RETRO_DEVICE_ID_ANALOG_X, "Left Stick X" },          \
    { p, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_LEFT, RETRO_DEVICE_ID_ANALOG_Y, "Left Stick Y" },          \
    { p, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_RIGHT, RETRO_DEVICE_ID_ANALOG_X, "Right Stick X" },        \
    { p, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_RIGHT, RETRO_DEVICE_ID_ANALOG_Y, "Right Stick Y" },
    PORT_DESC(0) PORT_DESC(1) PORT_DESC(2) PORT_DESC(3)
#undef PORT_DESC
    { 0, 0, 0, 0, NULL },
};

static bool frontend_spanish(void)
{
    unsigned lang = RETRO_LANGUAGE_ENGLISH;
    return env_cb && env_cb(RETRO_ENVIRONMENT_GET_LANGUAGE, &lang) && lang == RETRO_LANGUAGE_SPANISH;
}

static bool frontend_portuguese(void)
{
    unsigned lang = RETRO_LANGUAGE_ENGLISH;
    return env_cb && env_cb(RETRO_ENVIRONMENT_GET_LANGUAGE, &lang) &&
           (lang == RETRO_LANGUAGE_PORTUGUESE_BRAZIL || lang == RETRO_LANGUAGE_PORTUGUESE_PORTUGAL);
}

static uint8_t trigger(unsigned port, unsigned id)
{
    int v = input_state_cb(port, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_BUTTON, id);
    if (v <= 0) {
        v = input_state_cb(port, RETRO_DEVICE_JOYPAD, 0, id) ? 0x7FFF : 0;
    }
    return (uint8_t)(v >= 0x7FFF ? 255 : v * 255 / 0x7FFF);
}

static int16_t axis(unsigned port, unsigned index, unsigned id, bool invert)
{
    int v = input_state_cb(port, RETRO_DEVICE_ANALOG, index, id);
    if (invert) {
        v = -v;
    }
    return (int16_t)(v > 32767 ? 32767 : v < -32768 ? -32768 : v);
}

static void read_pads(void)
{
    input_poll_cb();
    if (g.sh && g.sh->players >= 1 && g.sh->players <= 4) g.pads = g.sh->players;
    uint32_t mask = 0;
    for (unsigned p = 0; p < 4; p++) {
        LrPad s;
        memset(&s, 0, sizeof(s));
        if (p < g.pads && g.port_device[p] != RETRO_DEVICE_NONE) {
            mask |= 1u << p;
            int b = 0;
#define JP(id) input_state_cb(p, RETRO_DEVICE_JOYPAD, 0, (id))
            if (JP(RETRO_DEVICE_ID_JOYPAD_UP)) b |= PAD_DPAD_UP;
            if (JP(RETRO_DEVICE_ID_JOYPAD_DOWN)) b |= PAD_DPAD_DOWN;
            if (JP(RETRO_DEVICE_ID_JOYPAD_LEFT)) b |= PAD_DPAD_LEFT;
            if (JP(RETRO_DEVICE_ID_JOYPAD_RIGHT)) b |= PAD_DPAD_RIGHT;
            if (JP(RETRO_DEVICE_ID_JOYPAD_START)) b |= PAD_START;
            if (JP(RETRO_DEVICE_ID_JOYPAD_SELECT)) b |= PAD_BACK;
            if (JP(RETRO_DEVICE_ID_JOYPAD_L3)) b |= PAD_LTHUMB;
            if (JP(RETRO_DEVICE_ID_JOYPAD_R3)) b |= PAD_RTHUMB;
            if (JP(RETRO_DEVICE_ID_JOYPAD_B)) b |= PAD_A;
            if (JP(RETRO_DEVICE_ID_JOYPAD_A)) b |= PAD_B;
            if (JP(RETRO_DEVICE_ID_JOYPAD_Y)) b |= PAD_X;
            if (JP(RETRO_DEVICE_ID_JOYPAD_X)) b |= PAD_Y;
            if (JP(RETRO_DEVICE_ID_JOYPAD_L)) b |= PAD_LB;
            if (JP(RETRO_DEVICE_ID_JOYPAD_R)) b |= PAD_RB;
            s.buttons = (uint16_t)b;
#undef JP
            s.analog[AN_LT] = trigger(p, RETRO_DEVICE_ID_JOYPAD_L2);
            s.analog[AN_RT] = trigger(p, RETRO_DEVICE_ID_JOYPAD_R2);
            s.lx = axis(p, RETRO_DEVICE_INDEX_ANALOG_LEFT, RETRO_DEVICE_ID_ANALOG_X, false);
            s.ly = axis(p, RETRO_DEVICE_INDEX_ANALOG_LEFT, RETRO_DEVICE_ID_ANALOG_Y, true);
            s.rx = axis(p, RETRO_DEVICE_INDEX_ANALOG_RIGHT, RETRO_DEVICE_ID_ANALOG_X, false);
            s.ry = axis(p, RETRO_DEVICE_INDEX_ANALOG_RIGHT, RETRO_DEVICE_ID_ANALOG_Y, true);
        }
        if (g.sh) {
            g.sh->pad[p] = s;
        }
    }
    if (g.sh) {
        g.sh->pads_connected = mask;
    }
}

static void send_rumble(void)
{
    if (!have_rumble || !g.sh) {
        return;
    }
    for (unsigned p = 0; p < 4; p++) {
        const uint16_t l = g.sh->rumble[p][0], r = g.sh->rumble[p][1];
        if (l != g.rumble_sent[p][0]) {
            rumble.set_rumble_state(p, RETRO_RUMBLE_STRONG, l);
            g.rumble_sent[p][0] = l;
        }
        if (r != g.rumble_sent[p][1]) {
            rumble.set_rumble_state(p, RETRO_RUMBLE_WEAK, r);
            g.rumble_sent[p][1] = r;
        }
    }
}

/* ------------------------------------------------------------ the run */

/* Extract the embedded Xenia executable once per build. */
static bool write_exe(void)
{
    HMODULE self = NULL;
    GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                       (LPCSTR)(void *)write_exe, &self);
    HRSRC r = FindResourceA(self, "XENIAEXE", MAKEINTRESOURCEA(10) /* RT_RCDATA */);
    HGLOBAL h = r ? LoadResource(self, r) : NULL;
    const uint8_t *bytes = h ? (const uint8_t *)LockResource(h) : NULL;
    const DWORD size = r ? SizeofResource(self, r) : 0;
    if (!bytes || !size) {
        lr_log(RETRO_LOG_ERROR, "the Xenia executable isn't in the core");
        return false;
    }
    uint32_t hash = 2166136261u;
    for (DWORD i = 0; i < size; i++) {
        hash = (hash ^ bytes[i]) * 16777619u;
    }
    wchar_t local[MAX_PATH];
    DWORD n = GetEnvironmentVariableW(L"LOCALAPPDATA", local, ARRAYSIZE(local));
    if (!n || n >= ARRAYSIZE(local)) {
        n = GetTempPathW(ARRAYSIZE(local), local);
        if (!n || n >= ARRAYSIZE(local)) {
            lr_log(RETRO_LOG_ERROR, "can't locate the Xenia cache directory");
            return false;
        }
    }
    swprintf(g.work, ARRAYSIZE(g.work), L"%ls\\xbox360_libretro", local);
    CreateDirectoryW(g.work, NULL);
    swprintf(g.exe, ARRAYSIZE(g.exe), L"%ls\\xenia_lr-%08x-%lu.exe", g.work, hash, (unsigned long)size);
    WIN32_FILE_ATTRIBUTE_DATA fa;
    if (GetFileAttributesExW(g.exe, GetFileExInfoStandard, &fa) && fa.nFileSizeLow == size && !fa.nFileSizeHigh) {
        return true;
    }
    wchar_t tmp[MAX_PATH * 2 + 16];
    swprintf(tmp, ARRAYSIZE(tmp), L"%ls.%lu.tmp", g.exe, (unsigned long)GetCurrentProcessId());
    HANDLE f = CreateFileW(tmp, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (f == INVALID_HANDLE_VALUE) {
        lr_log(RETRO_LOG_ERROR, "can't open the Xenia cache file (%lu)", GetLastError());
        return false;
    }
    DWORD w = 0;
    const BOOL ok = WriteFile(f, bytes, size, &w, NULL) && w == size;
    CloseHandle(f);
    if (!ok || !MoveFileExW(tmp, g.exe, MOVEFILE_REPLACE_EXISTING)) {
        const DWORD error = GetLastError();
        DeleteFileW(tmp);
        if (GetFileAttributesExW(g.exe, GetFileExInfoStandard, &fa) && fa.nFileSizeLow == size && !fa.nFileSizeHigh) {
            return true;    /* another process wrote it meanwhile */
        }
        lr_log(RETRO_LOG_ERROR, "can't write the Xenia cache file (%lu)", error);
        return false;
    }
    lr_log(RETRO_LOG_INFO, "Xenia extracted to the local cache");
    return true;
}

RETRO_API bool fliperama_xbox360_helper_path(wchar_t *path, size_t capacity)
{
    return path && capacity && write_exe() && wcscpy_s(path, capacity, g.exe) == 0;
}

RETRO_API bool fliperama_xbox360_shader_busy(void)
{
    if (!g.sh || g.sh->state == LR_STOPPED || g.ended) return false;
    if (g.sh->shader_activity) return true;
    /* Bridge short gaps between pipeline batches without flashing. */
    const uint64_t last = g.sh->shader_last_activity_ms;
    return last && GetTickCount64() - last < 450;
}

/* What the title's player earned: the next one the front end hasn't taken
 * (Fliperama shows it itself), false if none. A front end that never asks
 * gets a message instead (retro_run). */
typedef struct FliperamaAchievement {
    uint32_t gamerscore, award, icon_bytes;
    char name[256], text[512];
    uint8_t icon[65536];
} FliperamaAchievement;

static bool g_ach_asked;
static int64_t g_ach_seen;

static bool next_achievement(FliperamaAchievement *out)
{
    if (!g.sh) {
        return false;
    }
    const int64_t n = g.sh->ach_seq;
    if (g_ach_seen > n) {
        g_ach_seen = 0;
    }
    if (n - g_ach_seen > (int64_t)LR_ACH) {
        g_ach_seen = n - (int64_t)LR_ACH;
    }
    if (g_ach_seen >= n) {
        return false;
    }
    MemoryBarrier();
    const LrAchievement *a = &g.sh->ach[g_ach_seen++ % LR_ACH];
    out->gamerscore = a->gamerscore;
    out->award = a->award;
    out->icon_bytes = a->icon_bytes <= sizeof(out->icon) ? a->icon_bytes : 0;
    memcpy(out->name, a->name, sizeof(out->name));
    memcpy(out->text, a->text, sizeof(out->text));
    out->name[sizeof(out->name) - 1] = out->text[sizeof(out->text) - 1] = 0;
    memcpy(out->icon, a->icon, out->icon_bytes);
    return true;
}

RETRO_API bool fliperama_xbox360_next_achievement(FliperamaAchievement *out)
{
    g_ach_asked = true;
    return out && next_achievement(out);
}

RETRO_API void fliperama_xbox360_set_paused(bool paused)
{
    if (!g.sh || (g.sh->paused != 0) == paused) {
        return;
    }
    if (paused) {
        memset(g.sh->pad, 0, sizeof(g.sh->pad));
    } else {
        InterlockedExchange64((volatile LONG64 *)&g.sh->a_tail, g.sh->a_head);
        InterlockedExchange64((volatile LONG64 *)&g.sh->heartbeat_ms, (int64_t)GetTickCount64());
    }
    InterlockedExchange((volatile LONG *)&g.sh->paused, paused ? 1 : 0);
}

static bool full_path(const char *utf8, wchar_t *out, DWORD capacity)
{
    wchar_t path[MAX_PATH * 4];
    if (!MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8, -1, path, ARRAYSIZE(path))) {
        return false;
    }
    const DWORD n = GetFullPathNameW(path, capacity, out, NULL);
    return n && n < capacity;
}

static bool prepare_data_dir(const char *dir)
{
    wchar_t root[MAX_PATH * 4];
    if (dir) {
        if (!full_path(dir, root, ARRAYSIZE(root))) {
            return false;
        }
    } else {
        wcscpy_s(root, ARRAYSIZE(root), g.game);
        wchar_t *end = wcsrchr(root, L'\\');
        if (!end) {
            return false;
        }
        end[1] = L'\0';
    }
    const size_t length = wcslen(root);
    if (swprintf(g.data, ARRAYSIZE(g.data), L"%ls%lsxbox360", root,
                 root[length - 1] == L'\\' ? L"" : L"\\") < 0) {
        return false;
    }
    for (wchar_t *c = g.data + 3; *c; c++) {
        if (*c == L'\\') {
            *c = L'\0';
            CreateDirectoryW(g.data, NULL);
            *c = L'\\';
        }
    }
    if (CreateDirectoryW(g.data, NULL)) {
        return true;
    }
    const DWORD attributes = GetFileAttributesW(g.data);
    return attributes != INVALID_FILE_ATTRIBUTES && (attributes & FILE_ATTRIBUTE_DIRECTORY);
}

#ifndef PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY
#define PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY 0x00020007
#endif
#define POLICY_BOTTOM_UP_ASLR (0x00000001ull << 16)
#define POLICY_HIGH_ENTROPY_ASLR (0x00000001ull << 20)

struct game_locale {
    const char *option;
    unsigned retro, language, country;
};

static struct game_locale game_locale(void)
{
    static const struct game_locale locales[] = {
        { "en", RETRO_LANGUAGE_ENGLISH, 1, 103 },
        { "pt-br", RETRO_LANGUAGE_PORTUGUESE_BRAZIL, 9, 13 },
        { "pt-pt", RETRO_LANGUAGE_PORTUGUESE_PORTUGAL, 9, 84 },
        { "es", RETRO_LANGUAGE_SPANISH, 5, 31 },
        { "fr", RETRO_LANGUAGE_FRENCH, 4, 34 },
        { "de", RETRO_LANGUAGE_GERMAN, 3, 24 },
        { "it", RETRO_LANGUAGE_ITALIAN, 6, 50 },
        { "ja", RETRO_LANGUAGE_JAPANESE, 2, 53 },
        { "ko", RETRO_LANGUAGE_KOREAN, 7, 56 },
    };
    unsigned retro = RETRO_LANGUAGE_ENGLISH;
    if (env_cb) {
        env_cb(RETRO_ENVIRONMENT_GET_LANGUAGE, &retro);
    }
    for (unsigned i = 0; i < ARRAYSIZE(locales); i++) {
        if (locales[i].retro == retro) {
            return locales[i];
        }
    }
    return locales[0];
}

static bool start_run(void)
{
    wchar_t cmd[8192];
    const struct game_locale locale = game_locale();
    const int length = swprintf(cmd, ARRAYSIZE(cmd),
             L"\"%ls\" \"%ls\" --lr=%hs --lrpid=%lu \"--storage_root=%ls\" \"--log_file=%ls\\xenia.log\" "
             L"--lr_language=%u --lr_country=%u",
             g.exe, g.game, g.token, (unsigned long)GetCurrentProcessId(), g.data, g.data,
             locale.language, locale.country);
    if (length < 0 || (size_t)length >= ARRAYSIZE(cmd)) {
        lr_log(RETRO_LOG_ERROR, "the Xenia command line is too long");
        return false;
    }
    STARTUPINFOEXW si;
    ZeroMemory(&si, sizeof(si));
    si.StartupInfo.cb = sizeof(si);
    SIZE_T asz = 0;
    InitializeProcThreadAttributeList(NULL, 1, 0, &asz);
    LPPROC_THREAD_ATTRIBUTE_LIST list = asz ? malloc(asz) : NULL;
    const BOOL initialized = list && InitializeProcThreadAttributeList(list, 1, 0, &asz);
    DWORD64 policy = POLICY_BOTTOM_UP_ASLR | POLICY_HIGH_ENTROPY_ASLR;
    if (initialized &&
        UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &policy, sizeof(policy), NULL,
                                  NULL)) {
        si.lpAttributeList = list;
    }
    PROCESS_INFORMATION pi;
    const DWORD flags = CREATE_SUSPENDED | CREATE_NO_WINDOW | (si.lpAttributeList ? EXTENDED_STARTUPINFO_PRESENT : 0);
    BOOL ok = CreateProcessW(g.exe, cmd, NULL, NULL, FALSE, flags, NULL, g.work, &si.StartupInfo, &pi);
    if (!ok && si.lpAttributeList) {
        si.StartupInfo.cb = sizeof(STARTUPINFOW);
        ok = CreateProcessW(g.exe, cmd, NULL, NULL, FALSE, CREATE_SUSPENDED | CREATE_NO_WINDOW, NULL, g.work,
                            &si.StartupInfo, &pi);
    }
    const DWORD error = GetLastError();
    if (initialized) {
        DeleteProcThreadAttributeList(list);
    }
    free(list);
    if (!ok) {
        lr_log(RETRO_LOG_ERROR, "can't start Xenia (%lu)", error);
        return false;
    }
    if (g.job && !AssignProcessToJobObject(g.job, pi.hProcess)) {
        lr_log(RETRO_LOG_WARN, "the run isn't in the job (%lu): it may outlive the front end", GetLastError());
    }
    ResumeThread(pi.hThread);
    CloseHandle(pi.hThread);
    g.proc = pi.hProcess;
    lr_log(RETRO_LOG_INFO, "Xenia Edge started (Vulkan)");
    return true;
}

/* Record the exit status of the child process. */
static void follow_run(void)
{
    if (!g.proc || g.ended || WaitForSingleObject(g.proc, 0) != WAIT_OBJECT_0) {
        return;
    }
    DWORD code = 0;
    GetExitCodeProcess(g.proc, &code);
    CloseHandle(g.proc);
    g.proc = NULL;
    g.ended = true;
    lr_log(RETRO_LOG_INFO, "the run ended (code %lu)%s%s", (unsigned long)code, g.sh->error[0] ? ": " : "",
           g.sh->error);
    if (!g.told_error) {
        g.told_error = true;
        char msg[600];
        snprintf(msg, sizeof(msg), "Xbox 360: %s", g.sh->error[0] ? g.sh->error : "o jogo terminou.");
        notify(msg, 600);
    }
}

static void request_quit(void)
{
    g.sh->cmd = LR_CMD_QUIT;
    MemoryBarrier();
    InterlockedIncrement64((volatile LONG64 *)&g.sh->cmd_seq);
}

static void close_run(void)
{
    if (g.sh && g.proc && !g.ended) {
        request_quit();
        WaitForSingleObject(g.proc, 4200);
    }
    if (g.job) {
        TerminateJobObject(g.job, 0);
        CloseHandle(g.job);
        g.job = NULL;
    }
    if (g.proc) {
        TerminateProcess(g.proc, 0);
        CloseHandle(g.proc);
        g.proc = NULL;
    }
    if (g.sh) {
        UnmapViewOfFile(g.sh);
        g.sh = NULL;
    }
    if (g.map) {
        CloseHandle(g.map);
        g.map = NULL;
    }
    if (g.ev) {
        CloseHandle(g.ev);
        g.ev = NULL;
    }
    free(g.frame);
    g.frame = NULL;
    g.have_frame = false;
    g.pictures_seen = 0;
    g.geom_w = g.geom_h = 0;
    g.geom_aspect = 0;
    g.ended = false;
    g.told_error = false;
    if (have_rumble) {
        for (unsigned port = 0; port < 4; port++) {
            if (g.rumble_sent[port][0]) {
                rumble.set_rumble_state(port, RETRO_RUMBLE_STRONG, 0);
            }
            if (g.rumble_sent[port][1]) {
                rumble.set_rumble_state(port, RETRO_RUMBLE_WEAK, 0);
            }
        }
    }
    memset(g.rumble_sent, 0, sizeof(g.rumble_sent));
    have_rumble = false;
}

/* ------------------------------------------------------------ libretro */

RETRO_API unsigned retro_api_version(void)
{
    return RETRO_API_VERSION;
}

RETRO_API void retro_set_environment(retro_environment_t cb)
{
    env_cb = cb;
    struct retro_log_callback lc;
    if (cb(RETRO_ENVIRONMENT_GET_LOG_INTERFACE, &lc)) {
        log_cb = lc.log;
    }
    static const struct retro_controller_description pads_pt[] = {
        { "Controle de Xbox 360", RETRO_DEVICE_JOYPAD },
        { NULL, 0 },
    };
    static const struct retro_controller_info ports[] = {
        { pads_pt, 1 }, { pads_pt, 1 }, { pads_pt, 1 }, { pads_pt, 1 }, { NULL, 0 },
    };
    cb(RETRO_ENVIRONMENT_SET_CONTROLLER_INFO, (void *)ports);
}

RETRO_API void retro_set_video_refresh(retro_video_refresh_t cb)
{
    video_cb = cb;
}

RETRO_API void retro_set_audio_sample(retro_audio_sample_t cb)
{
    audio_cb = cb;
}

RETRO_API void retro_set_audio_sample_batch(retro_audio_sample_batch_t cb)
{
    audio_batch_cb = cb;
}

RETRO_API void retro_set_input_poll(retro_input_poll_t cb)
{
    input_poll_cb = cb;
}

RETRO_API void retro_set_input_state(retro_input_state_t cb)
{
    input_state_cb = cb;
}

RETRO_API void retro_init(void)
{
    memset(&g, 0, sizeof(g));
    for (unsigned p = 0; p < 4; p++) {
        g.port_device[p] = RETRO_DEVICE_JOYPAD;
    }
    g.pads = 2;
}

RETRO_API void retro_deinit(void)
{
    close_run();
}

RETRO_API void retro_get_system_info(struct retro_system_info *info)
{
    memset(info, 0, sizeof(*info));
    info->library_name = CORE_NAME;
    info->library_version = CORE_VERSION;
    info->valid_extensions = "iso|xex|zar";
    info->need_fullpath = true;
    info->block_extract = true;
}

RETRO_API void retro_get_system_av_info(struct retro_system_av_info *info)
{
    memset(info, 0, sizeof(*info));
    info->geometry.base_width = g.geom_w ? g.geom_w : 1280;
    info->geometry.base_height = g.geom_h ? g.geom_h : 720;
    info->geometry.max_width = LR_MAX_W;
    info->geometry.max_height = LR_MAX_H;
    info->geometry.aspect_ratio = g.geom_aspect > 0 ? g.geom_aspect : 16.0f / 9.0f;
    info->timing.fps = 60.0;
    info->timing.sample_rate = 48000.0;
}

RETRO_API void retro_set_controller_port_device(unsigned port, unsigned device)
{
    if (port < 4) {
        g.port_device[port] = device;
    }
}

RETRO_API void retro_reset(void)
{
    /* Xenia has no reset of its own: the run ends and starts again */
    if (!g.sh) {
        return;
    }
    if (g.proc) {
        request_quit();
        if (WaitForSingleObject(g.proc, 1500) != WAIT_OBJECT_0) {
            if (!TerminateProcess(g.proc, 0) || WaitForSingleObject(g.proc, 3000) != WAIT_OBJECT_0) {
                lr_log(RETRO_LOG_ERROR, "the previous Xenia process could not be stopped");
                return;
            }
        }
        CloseHandle(g.proc);
        g.proc = NULL;
    }
    g.ended = false;
    g.told_error = false;
    g.sh->state = LR_BOOTING;
    g.sh->error[0] = 0;
    g.sh->latest = -1;
    g.sh->pictures = 0;
    g.pictures_seen = 0;
    g.have_frame = false;
    g.sh->a_head = g.sh->a_tail = 0;
    for (unsigned port = 0; port < 4; port++) {
        g.sh->rumble[port][0] = g.sh->rumble[port][1] = 0;
    }
    if (!start_run()) {
        g.ended = true;
        notify("Xbox 360: o jogo não pôde ser reiniciado.", 300);
    }
}

/* the newest picture copied out of the block: true if there's a new one */
static bool take_picture(void)
{
    const int64_t pics = g.sh->pictures;
    if (pics == g.pictures_seen) {
        return false;
    }
    for (int tries = 0; tries < 4; tries++) {
        const int32_t i = g.sh->latest;
        if (i < 0 || i >= (int32_t)LR_FRAMES) {
            return false;
        }
        LrFrameHdr *fh = &g.sh->frame[i];
        const int64_t s0 = fh->seq;
        if (s0 & 1) {
            continue;
        }
        MemoryBarrier();
        const uint32_t w = fh->w, h = fh->h;
        const float aspect = fh->aspect;
        if (!w || !h || w > LR_MAX_W || h > LR_MAX_H) {
            return false;
        }
        if (!g.frame) {
            g.frame = (uint8_t *)malloc(LR_FRAME_BYTES);
            if (!g.frame) {
                return false;
            }
        }
        memcpy(g.frame, lr_pixels(g.sh, (unsigned)i), (size_t)w * h * 4);
        MemoryBarrier();
        if (fh->seq != s0) {
            continue;   /* written over meanwhile: again */
        }
        g.fw = w;
        g.fh = h;
        g.aspect = aspect > 0 ? aspect : (float)w / (float)h;
        g.pictures_seen = pics;
        g.have_frame = true;
        return true;
    }
    return false;
}

static void push_audio(void)
{
    static int16_t buf[4096 * 2];
    int64_t head = g.sh->a_head, tail = g.sh->a_tail;
    int64_t avail = head - tail;
    /* more than a tenth of a second queued (the front end was slow, or
     * away): the oldest dropped, the sound kept close to the picture */
    if (avail > 4800) {
        tail = head - 1600;
        avail = 1600;
    }
    while (avail > 0) {
        const int n = (int)(avail > 4096 ? 4096 : avail);
        for (int k = 0; k < n; k++) {
            const uint32_t at = (uint32_t)((tail + k) % LR_AUDIO_FRAMES) * 2;
            buf[k * 2] = g.sh->audio[at];
            buf[k * 2 + 1] = g.sh->audio[at + 1];
        }
        size_t accepted = (size_t)n;
        if (audio_batch_cb) {
            accepted = audio_batch_cb(buf, (size_t)n);
            if (accepted > (size_t)n) {
                accepted = (size_t)n;
            }
        } else if (audio_cb) {
            for (int k = 0; k < n; k++) {
                audio_cb(buf[k * 2], buf[k * 2 + 1]);
            }
        }
        tail += (int64_t)accepted;
        avail -= (int64_t)accepted;
        if (accepted < (size_t)n) {
            break;
        }
    }
    MemoryBarrier();
    InterlockedExchange64((volatile LONG64 *)&g.sh->a_tail, tail);
}

RETRO_API void retro_run(void)
{
    if (!g.sh) {
        return;
    }
    g.sh->heartbeat_ms = (int64_t)GetTickCount64();
    if (!g_ach_asked) {
        static FliperamaAchievement a;
        while (next_achievement(&a)) {
            char msg[400];
            if (a.award) {
                snprintf(msg, sizeof(msg), "%s", a.name);
            } else {
                snprintf(msg, sizeof(msg), "%uG - %s", a.gamerscore, a.name);
            }
            notify(msg, 300);
        }
    }
    read_pads();
    follow_run();
    if (!g.ended && g.sh->state == LR_STOPPED && g.sh->error[0] && !g.told_error) {
        g.told_error = true;
        char msg[600];
        snprintf(msg, sizeof(msg), "Xbox 360: %s", g.sh->error);
        notify(msg, 600);
        lr_log(RETRO_LOG_ERROR, "%s", g.sh->error);
    }
    /* a new picture, waiting a little for one due */
    bool fresh = take_picture();
    if (!fresh && !g.ended && g.ev) {
        if (WaitForSingleObject(g.ev, 6) == WAIT_OBJECT_0) {
            fresh = take_picture();
        }
    }
    if (fresh && (g.fw != g.geom_w || g.fh != g.geom_h || g.aspect != g.geom_aspect)) {
        g.geom_w = g.fw;
        g.geom_h = g.fh;
        g.geom_aspect = g.aspect;
        struct retro_game_geometry geo = { g.fw, g.fh, LR_MAX_W, LR_MAX_H, g.aspect };
        env_cb(RETRO_ENVIRONMENT_SET_GEOMETRY, &geo);
    }
    if (fresh) {
        video_cb(g.frame, g.fw, g.fh, (size_t)g.fw * 4);
    } else if (g.have_frame) {
        if (g.can_dupe) {
            video_cb(NULL, g.fw, g.fh, (size_t)g.fw * 4);
        } else {
            video_cb(g.frame, g.fw, g.fh, (size_t)g.fw * 4);
        }
    } else {
        /* booting: black */
        static uint32_t black[640 * 480];
        video_cb(black, 640, 480, 640 * 4);
    }
    push_audio();
    send_rumble();
}

RETRO_API bool retro_load_game(const struct retro_game_info *game)
{
    if (g.sh || !game || !game->path || !game->path[0]) {
        return false;
    }
    if (!full_path(game->path, g.game, ARRAYSIZE(g.game))) {
        lr_log(RETRO_LOG_ERROR, "invalid game path: %s", game->path);
        return false;
    }
    const DWORD attributes = GetFileAttributesW(g.game);
    if (attributes == INVALID_FILE_ATTRIBUTES || (attributes & FILE_ATTRIBUTE_DIRECTORY)) {
        lr_log(RETRO_LOG_ERROR, "game file not found: %s", game->path);
        return false;
    }
    enum retro_pixel_format fmt = RETRO_PIXEL_FORMAT_XRGB8888;
    if (!env_cb(RETRO_ENVIRONMENT_SET_PIXEL_FORMAT, &fmt)) {
        lr_log(RETRO_LOG_ERROR, "the front end doesn't take XRGB8888");
        return false;
    }
    env_cb(RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS,
           (void *)(frontend_portuguese() ? k_desc_pt : frontend_spanish() ? k_desc_es : k_desc_en));
    bool dupe = false;
    g.can_dupe = env_cb(RETRO_ENVIRONMENT_GET_CAN_DUPE, &dupe) && dupe;

    /* the run's data: the front end's save folder, else its system folder, else beside the game */
    const char *dir = NULL;
    if (!env_cb(RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY, &dir) || !dir || !dir[0]) {
        if (!env_cb(RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY, &dir) || !dir || !dir[0]) {
            dir = NULL;
        }
    }
    if (!prepare_data_dir(dir)) {
        lr_log(RETRO_LOG_ERROR, "can't create the Xbox 360 save directory");
        notify("Xbox 360: a pasta de saves não pôde ser criada.", 300);
        return false;
    }
    if (!write_exe()) {
        notify("Xbox 360: o emulador não pôde ser preparado.", 300);
        return false;
    }

    snprintf(g.token, sizeof(g.token), "%lu-%llu", (unsigned long)GetCurrentProcessId(),
             (unsigned long long)GetTickCount64());
    char name[160];
    snprintf(name, sizeof(name), LR_SHM_FMT, g.token);
    const uint64_t bytes = LR_SHM_BYTES;
    g.map = CreateFileMappingA(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, (DWORD)(bytes >> 32), (DWORD)bytes, name);
    g.sh = g.map ? (LrShm *)MapViewOfFile(g.map, FILE_MAP_ALL_ACCESS, 0, 0, 0) : NULL;
    if (!g.sh) {
        lr_log(RETRO_LOG_ERROR, "no shared block (%lu)", GetLastError());
        close_run();
        return false;
    }
    memset(g.sh, 0, sizeof(LrShm));
    g.sh->magic = LR_SHM_MAGIC;
    g.sh->version = LR_SHM_VERSION;
    g.sh->dll_pid = GetCurrentProcessId();
    g.sh->latest = -1;
    g.sh->state = LR_BOOTING;
    g.sh->heartbeat_ms = (int64_t)GetTickCount64();
    snprintf(name, sizeof(name), LR_EVENT_FMT, g.token);
    g.ev = CreateEventA(NULL, FALSE, FALSE, name);
    g.job = CreateJobObjectA(NULL, NULL);
    if (g.job) {
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION li;
        ZeroMemory(&li, sizeof(li));
        li.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(g.job, JobObjectExtendedLimitInformation, &li, sizeof(li));
    }
    read_pads();
    if (!start_run()) {
        notify("Xbox 360: o emulador não pôde ser iniciado.", 300);
        close_run();
        return false;
    }
    have_rumble = env_cb(RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE, &rumble) && rumble.set_rumble_state;
    lr_log(RETRO_LOG_INFO, "loaded %s", game->path);
    return true;
}

RETRO_API bool retro_load_game_special(unsigned type, const struct retro_game_info *info, size_t num)
{
    (void)type;
    (void)info;
    (void)num;
    return false;
}

RETRO_API void retro_unload_game(void)
{
    close_run();
}

RETRO_API unsigned retro_get_region(void)
{
    return RETRO_REGION_NTSC;
}

RETRO_API void *retro_get_memory_data(unsigned id)
{
    (void)id;
    return NULL;
}

RETRO_API size_t retro_get_memory_size(unsigned id)
{
    (void)id;
    return 0;
}

/* ------------------------------------------------------------ states */

/* The bridge does not implement libretro save states. */
RETRO_API size_t retro_serialize_size(void)
{
    return 0;
}

RETRO_API bool retro_serialize(void *data, size_t size)
{
    (void)data;
    (void)size;
    return false;
}

RETRO_API bool retro_unserialize(const void *data, size_t size)
{
    (void)data;
    (void)size;
    return false;
}

RETRO_API void retro_cheat_reset(void)
{
}

RETRO_API void retro_cheat_set(unsigned index, bool enabled, const char *code)
{
    (void)index;
    (void)enabled;
    (void)code;
}
