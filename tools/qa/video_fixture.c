/* Núcleo libretro de teste. Produz quadros conhecidos sem executar um jogo. */
#include <libretro.h>
#include <windows.h>
#include <GL/gl.h>
#include <string.h>

enum {
    SW_SIZE = 256,
    GL_WIDTH = 17,
    GL_HEIGHT = 13,
    GL_ALLOCATION = 32,
    PITCH_1555 = SW_SIZE * 2 + 3,
    PITCH_565 = SW_SIZE * 2 + 4,
    PITCH_8888 = SW_SIZE * 4 + 3,
};

static retro_environment_t environment;
static retro_video_refresh_t video;
static retro_input_poll_t input_poll;
static retro_input_state_t input_state;
static enum retro_pixel_format pixel_format;
static bool hardware, duplicate, invalid_pitch;
static unsigned char pixels[PITCH_8888 * SW_SIZE];

static void paint_gl_frame(void)
{
    glDisable(GL_SCISSOR_TEST);
    glClearColor(1, 0, 1, 1);
    glClear(GL_COLOR_BUFFER_BIT);
    glEnable(GL_SCISSOR_TEST);
    const GLfloat colors[][3] = {{1, 0, 0}, {0, 1, 0}, {0, 0, 1}, {1, 1, 0}};
    for (unsigned i = 0; i < 4; ++i) {
        glScissor(i % 2 ? 8 : 0, i < 2 ? 6 : 0, i % 2 ? 9 : 8, i < 2 ? 7 : 6);
        glClearColor(colors[i][0], colors[i][1], colors[i][2], 0.25f);
        glClear(GL_COLOR_BUFFER_BIT);
    }
    glDisable(GL_SCISSOR_TEST);
    glPixelStorei(GL_PACK_ROW_LENGTH, 128);
    glPixelStorei(GL_PACK_SKIP_ROWS, 2);
    glPixelStorei(GL_PACK_SKIP_PIXELS, 3);
    video(RETRO_HW_FRAME_BUFFER_VALID, GL_WIDTH, GL_HEIGHT, 0);
}

static void paint_sw_frame(void)
{
    const bool wide = pixel_format == RETRO_PIXEL_FORMAT_XRGB8888;
    const size_t pitch = wide ? PITCH_8888
                             : pixel_format == RETRO_PIXEL_FORMAT_RGB565 ? PITCH_565 : PITCH_1555;
    memset(pixels, 0xC5, sizeof(pixels));
    for (unsigned y = 0; y < SW_SIZE; ++y) {
        for (unsigned x = 0; x < SW_SIZE; ++x) {
            const uint16_t code = y * SW_SIZE + x;
            if (wide) {
                const uint32_t value = 0xA5000000u | (((code * 37u + 31u) & 255u) << 16) | code;
                memcpy(pixels + y * pitch + 4 * x, &value, sizeof(value));
            } else {
                memcpy(pixels + y * pitch + 2 * x, &code, sizeof(code));
            }
        }
    }
    video(pixels, SW_SIZE, SW_SIZE, pitch);
}

static bool pressed(unsigned id)
{
    return input_state(0, RETRO_DEVICE_JOYPAD, 0, id) != 0;
}

void retro_run(void)
{
    struct retro_variable scale = {"fixture_internal_resolution", NULL};
    environment(RETRO_ENVIRONMENT_GET_VARIABLE, &scale);
    input_poll();
    if (pressed(RETRO_DEVICE_ID_JOYPAD_SELECT)) {
        unsigned rotation = 1;
        environment(RETRO_ENVIRONMENT_SET_ROTATION, &rotation);
    }
    if (hardware) {
        paint_gl_frame();
        return;
    }
    if (pressed(RETRO_DEVICE_ID_JOYPAD_A)) {
        pixel_format = RETRO_PIXEL_FORMAT_RGB565;
    }
    if (pressed(RETRO_DEVICE_ID_JOYPAD_X)) {
        pixel_format = RETRO_PIXEL_FORMAT_XRGB8888;
    }
    duplicate |= pressed(RETRO_DEVICE_ID_JOYPAD_B);
    invalid_pitch |= pressed(RETRO_DEVICE_ID_JOYPAD_Y);
    if (invalid_pitch) {
        video(pixels, SW_SIZE, SW_SIZE, 1);
    } else if (duplicate) {
        video(NULL, SW_SIZE, SW_SIZE, 0);
    } else if (environment(RETRO_ENVIRONMENT_SET_PIXEL_FORMAT, &pixel_format)) {
        paint_sw_frame();
    }
}

void retro_get_system_info(struct retro_system_info *info)
{
    *info = (struct retro_system_info){"Video Fixture", "1", "nes", true, false};
}

void retro_get_system_av_info(struct retro_system_av_info *info)
{
    *info = (struct retro_system_av_info){
        hardware ? (struct retro_game_geometry){GL_WIDTH, GL_HEIGHT, GL_ALLOCATION, GL_ALLOCATION, 1.5f}
                 : (struct retro_game_geometry){SW_SIZE, SW_SIZE, SW_SIZE, SW_SIZE, 1.f},
        {60.0, 48000.0},
    };
}

bool retro_load_game(const struct retro_game_info *game)
{
    hardware = strstr(game->path, "fixture-opengl.nes") != NULL;
    duplicate = invalid_pitch = false;
    pixel_format = RETRO_PIXEL_FORMAT_0RGB1555;
    if (!hardware) {
        return true;
    }
    struct retro_hw_render_callback hw = {
        .context_type = RETRO_HW_CONTEXT_OPENGL_CORE,
        .bottom_left_origin = true,
        .version_major = 3,
        .version_minor = 3,
    };
    return environment(RETRO_ENVIRONMENT_SET_HW_RENDER, &hw);
}

void retro_set_environment(retro_environment_t callback)
{
    environment = callback;
    static const struct retro_variable variables[] = {
        {"fixture_internal_resolution", "Internal resolution; 1x|2x"},
        {NULL, NULL},
    };
    environment(RETRO_ENVIRONMENT_SET_VARIABLES, (void *)variables);
}

void retro_set_video_refresh(retro_video_refresh_t callback) { video = callback; }
void retro_set_input_poll(retro_input_poll_t callback) { input_poll = callback; }
void retro_set_input_state(retro_input_state_t callback) { input_state = callback; }
void retro_set_audio_sample(retro_audio_sample_t callback) { (void)callback; }
void retro_set_audio_sample_batch(retro_audio_sample_batch_t callback) { (void)callback; }
void retro_set_controller_port_device(unsigned port, unsigned device) { (void)port; (void)device; }
unsigned retro_api_version(void) { return RETRO_API_VERSION; }
void retro_init(void) {}
void retro_deinit(void) {}
void retro_reset(void) {}
void retro_unload_game(void) {}
size_t retro_serialize_size(void) { return 0; }
bool retro_serialize(void *data, size_t size) { (void)data; (void)size; return false; }
bool retro_unserialize(const void *data, size_t size) { (void)data; (void)size; return false; }
void *retro_get_memory_data(unsigned id) { (void)id; return NULL; }
size_t retro_get_memory_size(unsigned id) { (void)id; return 0; }
