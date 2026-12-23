// Panel OSD Tune Center: sprzet (Elecrow CrowPanel Advance 5.0).
// Piny, taktowanie i sekwencja startu wedlug przykladow Elecrow V1.0, V1.1 i V1.2/V1.3.
#include <Arduino.h>
#include <Wire.h>
#include <esp_lcd_panel_ops.h>
#include <esp_lcd_panel_rgb.h>
#include <freertos/FreeRTOS.h>
#include <freertos/semphr.h>
#include <lvgl.h>
#include "panel.h"

static const int W = 800, H = 480;
static const uint8_t MCU = 0x30, EXPANDER = 0x18;
static uint8_t touch_addr = 0;
static esp_lcd_panel_handle_t lcd;
static SemaphoreHandle_t vsync;

static bool i2c_found(uint8_t a) { Wire.beginTransmission(a); return Wire.endTransmission() == 0; }
static void mcu_cmd(uint8_t c) { Wire.beginTransmission(MCU); Wire.write(c); Wire.endTransmission(); }
static void exp_write(uint8_t reg, uint8_t v) { Wire.beginTransmission(EXPANDER); Wire.write(reg); Wire.write(v); Wire.endTransmission(); }

static bool find_touch() {
  touch_addr = i2c_found(0x5D) ? 0x5D : i2c_found(0x14) ? 0x14 : 0;
  return touch_addr != 0;
}

static void start_board() {
  Wire.begin(15, 16, 400000);
  delay(50);
  if (!i2c_found(MCU) && i2c_found(EXPANDER)) {
    // V1.0: podswietlenie i reset dotyku przez ekspander PCA9557
    pinMode(1, OUTPUT);
    digitalWrite(1, LOW);
    exp_write(1, 0x02);             // wyjscia: 1 = podswietlenie wlaczone, 2 = reset dotyku
    exp_write(3, (uint8_t)~0x1E);   // linie 1-4 jako wyjscia
    delay(20);
    exp_write(1, 0x06);
    delay(100);
    pinMode(1, INPUT);
    find_touch();
    Serial.println("# plytka V1.0");
    return;
  }
  // V1.1 i nowsze: mikrokontroler pod 0x30
  for (int i = 0; i < 15 && !(i2c_found(MCU) && find_touch()); i++) {
    mcu_cmd(250);                   // budzenie dotyku, V1.2 i nowsze
    mcu_cmd(0x19);                  // budzenie dotyku, V1.1
    pinMode(1, OUTPUT);
    digitalWrite(1, LOW);
    delay(120);
    pinMode(1, INPUT);
    delay(100);
  }
  // 0x10 to pelna jasnosc na V1.1, a na V1.2+ poziom 16 z 0-244 (0 = najjasniej)
  mcu_cmd(0x10);
  Serial.printf("# mikrokontroler: %s, dotyk: 0x%02X\n", i2c_found(MCU) ? "jest" : "brak", touch_addr);
}

static bool IRAM_ATTR on_vsync(esp_lcd_panel_handle_t, const esp_lcd_rgb_panel_event_data_t *, void *) {
  BaseType_t woken = pdFALSE;
  xSemaphoreGiveFromISR(vsync, &woken);
  return woken == pdTRUE;
}

static void start_lcd() {
  vsync = xSemaphoreCreateBinary();
  esp_lcd_rgb_panel_config_t c = {};
  c.clk_src = LCD_CLK_SRC_DEFAULT;
  c.timings.pclk_hz = 18000000;
  c.timings.h_res = W;
  c.timings.v_res = H;
  c.timings.hsync_pulse_width = 4;
  c.timings.hsync_back_porch = 8;
  c.timings.hsync_front_porch = 8;
  c.timings.vsync_pulse_width = 4;
  c.timings.vsync_back_porch = 8;
  c.timings.vsync_front_porch = 8;
  c.timings.flags.pclk_active_neg = 1;
  c.timings.flags.pclk_idle_high = 1;
  c.data_width = 16;
  c.bits_per_pixel = 16;
  c.num_fbs = 2;
  c.bounce_buffer_size_px = W * 20;
  c.dma_burst_size = 64;
  c.hsync_gpio_num = GPIO_NUM_40;
  c.vsync_gpio_num = GPIO_NUM_41;
  c.de_gpio_num = GPIO_NUM_42;
  c.pclk_gpio_num = GPIO_NUM_39;
  c.disp_gpio_num = -1;
  const int pins[16] = {21, 47, 48, 45, 38, 9, 10, 11, 12, 13, 14, 7, 17, 18, 3, 46};
  for (int i = 0; i < 16; i++) c.data_gpio_nums[i] = pins[i];
  c.flags.fb_in_psram = 1;
  c.flags.bb_invalidate_cache = 1;
  ESP_ERROR_CHECK(esp_lcd_new_rgb_panel(&c, &lcd));
  esp_lcd_rgb_panel_event_callbacks_t cb = {};
  cb.on_vsync = on_vsync;
  ESP_ERROR_CHECK(esp_lcd_rgb_panel_register_event_callbacks(lcd, &cb, nullptr));
  ESP_ERROR_CHECK(esp_lcd_panel_reset(lcd));
  ESP_ERROR_CHECK(esp_lcd_panel_init(lcd));
}

static void flush(lv_display_t *d, const lv_area_t *, uint8_t *px) {
  if (lv_display_flush_is_last(d)) {
    xSemaphoreTake(vsync, 0);
    if (esp_lcd_panel_draw_bitmap(lcd, 0, 0, W, H, px) == ESP_OK) xSemaphoreTake(vsync, pdMS_TO_TICKS(100));
  }
  lv_display_flush_ready(d);
}

// Dotyk GT911: rejestr 0x814E = stan, 0x8150 = X i Y pierwszego palca
static void read_touch(lv_indev_t *, lv_indev_data_t *data) {
  static int16_t x, y;
  static bool down;
  if (touch_addr) {
    Wire.beginTransmission(touch_addr);
    Wire.write(0x81); Wire.write(0x4E);
    if (Wire.endTransmission() == 0 && Wire.requestFrom(touch_addr, (uint8_t)1) == 1) {
      uint8_t st = Wire.read();
      if (st & 0x80) {
        down = (st & 0x0F) > 0;
        if (down) {
          Wire.beginTransmission(touch_addr);
          Wire.write(0x81); Wire.write(0x50);
          Wire.endTransmission();
          if (Wire.requestFrom(touch_addr, (uint8_t)4) == 4) {
            uint8_t b[4];
            for (uint8_t &v : b) v = Wire.read();
            x = constrain(b[0] | b[1] << 8, 0, W - 1);
            y = constrain(b[2] | b[3] << 8, 0, H - 1);
          }
        }
        Wire.beginTransmission(touch_addr);
        Wire.write(0x81); Wire.write(0x4E); Wire.write((uint8_t)0);
        Wire.endTransmission();
      }
    }
  }
  data->point.x = x;
  data->point.y = y;
  data->state = down ? LV_INDEV_STATE_PRESSED : LV_INDEV_STATE_RELEASED;
}

static uint32_t tick() { return millis(); }
static void send(const char *line) { Serial.println(line); }

void setup() {
  Serial.setRxBufferSize(4096);
  Serial.begin(115200);
  start_board();
  start_lcd();
  lv_init();
  lv_tick_set_cb(tick);
  void *a, *b;
  ESP_ERROR_CHECK(esp_lcd_rgb_panel_get_frame_buffer(lcd, 2, &a, &b));
  const size_t size = W * H * 2;
  memset(a, 0, size);
  memset(b, 0, size);
  lv_display_t *d = lv_display_create(W, H);
  lv_display_set_color_format(d, LV_COLOR_FORMAT_RGB565);
  lv_display_set_flush_cb(d, flush);
  lv_display_set_buffers(d, a, b, size, LV_DISPLAY_RENDER_MODE_DIRECT);
  lv_indev_t *in = lv_indev_create();
  lv_indev_set_type(in, LV_INDEV_TYPE_POINTER);
  lv_indev_set_read_cb(in, read_touch);
  panel_begin(send, millis());
}

void loop() {
  static char line[2048];
  static size_t n;
  static bool skip;
  while (Serial.available()) {
    char c = Serial.read();
    if (c == '\n' || c == '\r') {
      if (n && !skip) { line[n] = 0; panel_receive(line, millis()); }
      n = 0;
      skip = false;
    } else if (n < sizeof line - 1) line[n++] = c;
    else skip = true;               // za dluga linia: pomijamy ja w calosci
  }
  panel_tick(millis());
  lv_timer_handler();
  delay(2);
}
