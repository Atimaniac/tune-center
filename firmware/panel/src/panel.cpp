#include "panel.h"
#include <ArduinoJson.h>
#include <lvgl.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

LV_FONT_DECLARE(f_text14) LV_FONT_DECLARE(f_text16) LV_FONT_DECLARE(f_bold18) LV_FONT_DECLARE(f_bold22)
LV_FONT_DECLARE(f_bold26) LV_FONT_DECLARE(f_num38) LV_FONT_DECLARE(f_num72) LV_FONT_DECLARE(f_num104)
LV_FONT_DECLARE(f_tab15)
LV_IMAGE_DECLARE(img_fan40);
LV_IMAGE_DECLARE(img_fan52);

// Kolory wygladu: zwykly i czerwony (alarm temperatury). W kazdym wierszu
// wszystkie wartosci musza byc rozne, bo recolor() szuka w nim starego koloru.
enum { P_BG, P_CARD, P_BTN, P_PROF, P_TEXT, P_DIM, P_ACCENT, P_AMBER, P_COUNT };
static const uint32_t PALETTE[2][P_COUNT] = {
  {0x07090B, 0x11161A, 0x242C33, 0x1B2227, 0xF2F4F5, 0xA7B1B9, 0x3DD6C6, 0xFFB02E},
  {0x2A0305, 0x4A080C, 0x7A141A, 0x63100F, 0xFFF4F2, 0xF0B8B4, 0xFF5A4F, 0xFFC24A},
};
static bool alarm_look;           // teraz rysujemy czerwony wyglad
static lv_color_t pal(int i) { return lv_color_hex(PALETTE[alarm_look][i]); }
#define C_BG pal(P_BG)
#define C_CARD pal(P_CARD)
#define C_BTN pal(P_BTN)
#define C_PROF pal(P_PROF)
#define C_TEXT pal(P_TEXT)
#define C_DIM pal(P_DIM)
#define C_TEAL pal(P_ACCENT)
#define C_AMBER pal(P_AMBER)

static const int SLOTS = 6;       // 0-1: duze pola, 2-5: male
static const int FANS = 3;
static const int PROFILES = 3;
static const int HIST = 60;       // probek na wykresie
static const uint32_t LINK_TIMEOUT = 5000;
static const uint32_t CONFIRM_TIMEOUT = 2500;
static const uint32_t HELLO_PERIOD = 2000;

struct Slot {
  char label[24], unit[8];
  float warn, lo, hi;             // warn NAN = bez ostrzezenia
  int dec, fan;                   // fan: ktory wentylator pokazac przy duzym polu, -1 = zaden
  float value;                    // NAN = brak odczytu
};
struct Fan { char id[12], name[16]; int min, pct, rpm, pending; uint32_t pending_at; };
struct Profile { char id[16], name[20]; };

static Slot slot[SLOTS];
static Fan fan[FANS];
static Profile profile[PROFILES];
static float load_pct[2] = {NAN, NAN};
static float hist[2][HIST];
static int hist_n[2];
static char cur_profile[16];
static char alarm_name[24];       // podzespol powyzej progu; pusty = zwykly wyglad
static bool manual_mode, linked, have_layout;
static uint32_t last_data, last_hello;
static uint32_t now_ms;
static void (*send_line)(const char *);

static lv_obj_t *page[2], *tab_btn[2], *note;
static lv_obj_t *hero_name[2], *hero_val[2], *hero_unit[2], *hero_load[2], *hero_load_box[2], *hero_fan_box[2], *hero_rpm[2], *hero_icon[2], *hero_chart[2];
static lv_obj_t *small_name[4], *small_val[4], *small_unit[4];
static lv_obj_t *fan_name[FANS], *fan_rpm[FANS], *fan_pct[FANS], *fan_icon[FANS], *fan_seg[FANS][10];
static lv_obj_t *prof_btn[PROFILES], *prof_lbl[PROFILES];
static int spin[FANS];

static void copy(char *dst, size_t n, const char *src) {
  if (!src) return;
  strncpy(dst, src, n - 1);
  dst[n - 1] = 0;
  // nie zostawiaj uciętego znaku UTF-8 na koncu
  size_t len = strlen(dst), i = len;
  while (i > 0 && ((uint8_t)dst[i - 1] & 0xC0) == 0x80) i--;
  if (i > 0) {
    uint8_t c = dst[i - 1];
    size_t need = c >= 0xF0 ? 4 : c >= 0xE0 ? 3 : c >= 0xC0 ? 2 : 1;
    if (len - (i - 1) < need) dst[i - 1] = 0;
  }
}
static int clampi(int v, int lo, int hi) { return v < lo ? lo : v > hi ? hi : v; }
static int shown_pct(int i) { return fan[i].pending >= 0 ? fan[i].pending : fan[i].pct; }
static bool is_hot(const Slot &s) { return linked && !isnan(s.warn) && !isnan(s.value) && s.value >= s.warn; }

// Tekst ustawiamy tylko przy zmianie, zeby nie przerysowywac ekranu bez potrzeby.
static void set_text(lv_obj_t *l, const char *t) { if (strcmp(lv_label_get_text(l), t)) lv_label_set_text(l, t); }
static void set_color(lv_obj_t *o, lv_color_t c) {
  if (!lv_color_eq(lv_obj_get_style_text_color(o, 0), c)) lv_obj_set_style_text_color(o, c, 0);
}
static void set_bg(lv_obj_t *o, lv_color_t c) {
  if (!lv_color_eq(lv_obj_get_style_bg_color(o, 0), c)) lv_obj_set_style_bg_color(o, c, 0);
}
static void show(lv_obj_t *o, bool on) { if (on) lv_obj_remove_flag(o, LV_OBJ_FLAG_HIDDEN); else lv_obj_add_flag(o, LV_OBJ_FLAG_HIDDEN); }
static void fmt(char *buf, size_t n, float v, int dec) {
  if (!linked || isnan(v)) { snprintf(buf, n, "–"); return; }
  snprintf(buf, n, "%.*f", dec, (double)v);
  for (char *p = buf; *p; p++) if (*p == '.') *p = ',';
}

// Zamienia kolory starego wygladu na nowe w obiekcie i we wszystkim, co zawiera.
static void recolor(lv_obj_t *o, const uint32_t *from, const uint32_t *to) {
  lv_color_t bg = lv_obj_get_style_bg_color(o, 0), text = lv_obj_get_style_text_color(o, 0);
  lv_color_t img = lv_obj_get_style_image_recolor(o, 0);
  // Najpierw dzieci: kolor tekstu dziedzicza po rodzicu.
  for (uint32_t i = 0; i < lv_obj_get_child_count(o); i++) recolor(lv_obj_get_child(o, i), from, to);
  for (int i = 0; i < P_COUNT; i++) {
    lv_color_t c = lv_color_hex(from[i]), n = lv_color_hex(to[i]);
    if (lv_color_eq(bg, c)) lv_obj_set_style_bg_color(o, n, 0);
    if (lv_color_eq(text, c)) lv_obj_set_style_text_color(o, n, 0);
    if (lv_color_eq(img, c)) lv_obj_set_style_image_recolor(o, n, 0);
  }
}
static void set_look(bool alarm) {
  if (alarm == alarm_look) return;
  recolor(lv_screen_active(), PALETTE[alarm_look], PALETTE[alarm]);
  alarm_look = alarm;
  lv_obj_invalidate(lv_screen_active());
}

static void refresh() {
  set_look(linked && alarm_name[0]);
  char b[48];
  const char *hot = nullptr;
  for (int i = 0; i < 2; i++) {
    Slot &s = slot[i];
    fmt(b, sizeof b, s.value, s.dec);
    const lv_font_t *f = strlen(b) <= 2 || !linked || isnan(s.value) ? &f_num104 : &f_num72;
    if (lv_obj_get_style_text_font(hero_val[i], 0) != f) {
      lv_obj_set_style_text_font(hero_val[i], f, 0);
      lv_obj_set_y(hero_val[i], f == &f_num104 ? 47 + (88 - (int)f->line_height) / 2 : 47 + (88 - (int)f->line_height) / 2);
    }
    set_text(hero_val[i], b);
    set_text(hero_unit[i], s.unit);
    set_text(hero_name[i], s.label);
    lv_obj_update_layout(hero_val[i]);
    lv_obj_set_pos(hero_unit[i], 16 + lv_obj_get_width(hero_val[i]) + 8, 46);
    bool h = is_hot(s);
    set_color(hero_val[i], h ? C_AMBER : C_TEXT);
    set_color(hero_unit[i], h ? C_AMBER : C_TEXT);
    if (h && !hot) hot = s.label;

    show(hero_load_box[i], !isnan(load_pct[i]) && linked);
    if (!isnan(load_pct[i])) { snprintf(b, sizeof b, "%d%%", (int)lroundf(load_pct[i])); set_text(hero_load[i], b); }
    bool has_fan = s.fan >= 0 && s.fan < FANS && linked;
    show(hero_fan_box[i], has_fan);
    if (has_fan) { snprintf(b, sizeof b, "%d", fan[s.fan].rpm); set_text(hero_rpm[i], b); }
  }
  for (int i = 0; i < 4; i++) {
    Slot &s = slot[i + 2];
    fmt(b, sizeof b, s.value, s.dec);
    set_text(small_val[i], b);
    set_text(small_name[i], s.label);
    set_text(small_unit[i], s.unit);
    lv_obj_update_layout(small_val[i]);
    lv_obj_set_x(small_unit[i], 16 + lv_obj_get_width(small_val[i]) + 6);
    bool h = is_hot(s);
    set_color(small_val[i], h ? C_AMBER : C_TEXT);
    if (h && !hot) hot = s.label;
  }
  for (int i = 0; i < FANS; i++) {
    int p = shown_pct(i);
    set_text(fan_name[i], fan[i].name);
    if (linked) snprintf(b, sizeof b, "%d RPM", fan[i].rpm); else snprintf(b, sizeof b, "– RPM");
    set_text(fan_rpm[i], b);
    if (linked) snprintf(b, sizeof b, "%d%%", p); else snprintf(b, sizeof b, "–");
    set_text(fan_pct[i], b);
    for (int k = 0; k < 10; k++) set_bg(fan_seg[i][k], linked && p >= (k + 1) * 10 - 5 ? C_TEAL : C_BTN);
  }
  for (int i = 0; i < PROFILES; i++) {
    bool on = linked && !manual_mode && !strcmp(cur_profile, profile[i].id);
    set_text(prof_lbl[i], profile[i].name);
    set_bg(prof_btn[i], on ? C_TEAL : C_PROF);
    set_color(prof_lbl[i], on ? C_BG : linked ? C_TEXT : C_DIM);
  }
  if (!linked) snprintf(b, sizeof b, "Czekam na Tune Center");
  else if (alarm_look) snprintf(b, sizeof b, "Wysoka temperatura: %s", alarm_name);
  else if (hot) snprintf(b, sizeof b, "Wysoki odczyt: %s", hot);
  else if (manual_mode) snprintf(b, sizeof b, "Wentylatory ustawione ręcznie");
  else snprintf(b, sizeof b, "Połączono z Tune Center");
  set_text(note, b);
  set_color(note, alarm_look ? C_TEXT : hot ? C_AMBER : C_DIM);
}

// ---- Dotyk -> PC ----
static void cmd_fan(int i, int pct) {
  if (!linked) return;
  pct = clampi(pct, fan[i].min, 100);
  if (pct == shown_pct(i)) return;
  fan[i].pending = pct;
  fan[i].pending_at = now_ms;
  char b[80];
  snprintf(b, sizeof b, "{\"cmd\":\"fan\",\"id\":\"%s\",\"pct\":%d}", fan[i].id, pct);
  send_line(b);
  refresh();
}
static void on_seg(lv_event_t *e) { int d = (int)(intptr_t)lv_event_get_user_data(e); cmd_fan(d / 100, (d % 100 + 1) * 10); }
static void on_minus(lv_event_t *e) { int i = (int)(intptr_t)lv_event_get_user_data(e); cmd_fan(i, shown_pct(i) - 5); }
static void on_plus(lv_event_t *e) { int i = (int)(intptr_t)lv_event_get_user_data(e); cmd_fan(i, shown_pct(i) + 5); }
static void on_profile(lv_event_t *e) {
  if (!linked) return;
  char b[80];
  snprintf(b, sizeof b, "{\"cmd\":\"profile\",\"id\":\"%s\"}", profile[(int)(intptr_t)lv_event_get_user_data(e)].id);
  for (int i = 0; i < FANS; i++) fan[i].pending = -1;
  send_line(b);
}
static void select_tab(int t) {
  for (int i = 0; i < 2; i++) {
    show(page[i], i == t);
    lv_obj_set_style_bg_opa(tab_btn[i], i == t ? LV_OPA_COVER : LV_OPA_TRANSP, 0);
    lv_obj_set_style_text_color(tab_btn[i], i == t ? C_TEAL : C_DIM, 0);
  }
}
static void on_tab(lv_event_t *e) { select_tab((int)(intptr_t)lv_event_get_user_data(e)); }

// ---- Rysowanie ----
static void on_chart_draw(lv_event_t *e) {
  int h = (int)(intptr_t)lv_event_get_user_data(e);
  int n = hist_n[h];
  if (n < 2 || !linked) return;
  lv_obj_t *o = (lv_obj_t *)lv_event_get_target(e);
  lv_layer_t *layer = lv_event_get_layer(e);
  lv_area_t a;
  lv_obj_get_coords(o, &a);
  int W = lv_area_get_width(&a), H = lv_area_get_height(&a);
  float lo = slot[h].lo, span = slot[h].hi - lo;
  if (!(span > 0)) span = 1;
  auto yat = [&](float v) { float k = (v - lo) / span; k = k < 0 ? 0 : k > 1 ? 1 : k; return a.y1 + H - 4 - k * (H - 8); };
  auto xat = [&](int i) { return a.x1 + (float)(HIST - n + i) * (W - 1) / (HIST - 1); };
  lv_color_t c = is_hot(slot[h]) ? C_AMBER : C_TEAL;
  lv_draw_rect_dsc_t r;
  lv_draw_rect_dsc_init(&r);
  r.bg_color = c;
  r.bg_opa = 36;
  for (int i = 0; i + 1 < n; i++) {
    float x0 = xat(i), x1 = xat(i + 1), y0 = yat(hist[h][i]), y1 = yat(hist[h][i + 1]);
    for (int x = (int)x0; x < (int)x1; x += 2) {
      float k = (x - x0) / (x1 - x0);
      int right = x + 1 < (int)x1 - 1 ? x + 1 : (int)x1 - 1;
      lv_area_t q = {x, (int32_t)(y0 + (y1 - y0) * k), right, a.y2};
      lv_draw_rect(layer, &r, &q);
    }
  }
  lv_draw_line_dsc_t l;
  lv_draw_line_dsc_init(&l);
  l.color = c;
  l.width = 3;
  l.round_start = l.round_end = 1;
  for (int i = 0; i + 1 < n; i++) {
    l.p1.x = (lv_value_precise_t)xat(i); l.p1.y = (lv_value_precise_t)yat(hist[h][i]);
    l.p2.x = (lv_value_precise_t)xat(i + 1); l.p2.y = (lv_value_precise_t)yat(hist[h][i + 1]);
    lv_draw_line(layer, &l);
  }
}
static void on_spin(lv_timer_t *) {
  if (!linked) return;
  for (int i = 0; i < FANS; i++) {
    if (fan[i].rpm <= 0) continue;
    spin[i] = (spin[i] + clampi(fan[i].rpm / 5, 40, 400)) % 3600;
    if (!lv_obj_has_flag(page[1], LV_OBJ_FLAG_HIDDEN)) lv_image_set_rotation(fan_icon[i], spin[i]);
    else for (int h = 0; h < 2; h++) if (slot[h].fan == i) lv_image_set_rotation(hero_icon[h], spin[i]);
  }
}

static lv_obj_t *box(lv_obj_t *parent, int x, int y, int w, int h, lv_color_t bg, int radius) {
  lv_obj_t *o = lv_obj_create(parent);
  lv_obj_remove_style_all(o);
  lv_obj_set_pos(o, x, y);
  lv_obj_set_size(o, w, h);
  lv_obj_set_style_bg_color(o, bg, 0);
  lv_obj_set_style_bg_opa(o, LV_OPA_COVER, 0);
  lv_obj_set_style_radius(o, radius, 0);
  lv_obj_remove_flag(o, LV_OBJ_FLAG_SCROLLABLE);
  lv_obj_remove_flag(o, LV_OBJ_FLAG_CLICKABLE);
  return o;
}
static lv_obj_t *clear_box(lv_obj_t *p, int x, int y, int w, int h) {
  lv_obj_t *o = box(p, x, y, w, h, C_BG, 0);
  lv_obj_set_style_bg_opa(o, LV_OPA_TRANSP, 0);
  return o;
}
static lv_obj_t *button(lv_obj_t *p, int x, int y, int w, int h, lv_color_t bg, lv_event_cb_t cb, int data) {
  lv_obj_t *o = box(p, x, y, w, h, bg, 8);
  lv_obj_add_flag(o, LV_OBJ_FLAG_CLICKABLE);
  lv_obj_set_style_opa(o, LV_OPA_70, LV_STATE_PRESSED);
  lv_obj_add_event_cb(o, cb, LV_EVENT_CLICKED, (void *)(intptr_t)data);
  return o;
}
static lv_obj_t *label(lv_obj_t *p, const lv_font_t *f, lv_color_t c, const char *t) {
  lv_obj_t *o = lv_label_create(p);
  lv_obj_set_style_text_font(o, f, 0);
  lv_obj_set_style_text_color(o, c, 0);
  lv_label_set_text(o, t);
  return o;
}
static lv_obj_t *icon(lv_obj_t *p, const lv_image_dsc_t *img, int x, int y, lv_color_t c) {
  lv_obj_t *o = lv_image_create(p);
  lv_image_set_src(o, img);
  lv_image_set_antialias(o, true);
  lv_obj_set_pos(o, x, y);
  lv_obj_set_style_image_recolor(o, c, 0);
  lv_obj_set_style_image_recolor_opa(o, LV_OPA_COVER, 0);
  return o;
}

static void build() {
  lv_obj_t *scr = lv_screen_active();
  lv_obj_set_style_bg_color(scr, C_BG, 0);
  lv_obj_set_style_bg_opa(scr, LV_OPA_COVER, 0);
  lv_obj_remove_flag(scr, LV_OBJ_FLAG_SCROLLABLE);

  const char *tabs[2] = {"MONITOR", "FAN"};
  for (int i = 0; i < 2; i++) {
    tab_btn[i] = button(scr, 16 + i * 140, 16, 132, 44, C_BTN, on_tab, i);
    lv_obj_t *l = lv_label_create(tab_btn[i]);
    lv_obj_set_style_text_font(l, &f_tab15, 0);
    lv_label_set_text(l, tabs[i]);
    lv_obj_center(l);
  }
  note = label(scr, &f_text16, C_DIM, "");
  lv_obj_align(note, LV_ALIGN_TOP_RIGHT, -16, 28);

  for (int i = 0; i < 2; i++) page[i] = clear_box(scr, 16, 72, 768, 324);

  for (int i = 0; i < 2; i++) {
    lv_obj_t *c = box(page[0], i * 390, 0, 378, 220, C_CARD, 10);
    hero_chart[i] = clear_box(c, 0, 136, 378, 84);
    lv_obj_add_event_cb(hero_chart[i], on_chart_draw, LV_EVENT_DRAW_MAIN, (void *)(intptr_t)i);
    hero_name[i] = label(c, &f_bold18, C_DIM, "");
    lv_obj_set_pos(hero_name[i], 16, 12);
    hero_val[i] = label(c, &f_num38, C_TEXT, "");
    lv_obj_set_x(hero_val[i], 14);
    hero_unit[i] = label(c, &f_bold26, C_TEXT, "");

    hero_load_box[i] = clear_box(c, 192, 10, 170, 34);
    hero_load[i] = label(hero_load_box[i], &f_bold26, C_TEXT, "");
    lv_obj_align(hero_load[i], LV_ALIGN_RIGHT_MID, 0, 0);
    lv_obj_t *t = label(hero_load_box[i], &f_text14, C_DIM, "obciążenie");
    lv_obj_align(t, LV_ALIGN_RIGHT_MID, -84, 3);

    hero_fan_box[i] = clear_box(c, 222, 54, 140, 52);
    hero_icon[i] = icon(hero_fan_box[i], &img_fan40, 12, 5, C_DIM);
    hero_rpm[i] = label(hero_fan_box[i], &f_bold26, C_TEXT, "");
    lv_obj_align(hero_rpm[i], LV_ALIGN_TOP_RIGHT, 0, 0);
    t = label(hero_fan_box[i], &f_text14, C_DIM, "RPM");
    lv_obj_align(t, LV_ALIGN_BOTTOM_RIGHT, 0, 0);
  }
  lv_obj_t *strip = box(page[0], 0, 232, 768, 92, C_CARD, 10);
  for (int i = 0; i < 4; i++) {
    lv_obj_t *c = clear_box(strip, i * 192, 0, 192, 92);
    small_name[i] = label(c, &f_text16, C_DIM, "");
    lv_obj_set_pos(small_name[i], 16, 12);
    lv_obj_set_width(small_name[i], 170);
    lv_label_set_long_mode(small_name[i], LV_LABEL_LONG_DOT);
    small_val[i] = label(c, &f_num38, C_TEXT, "");
    lv_obj_set_pos(small_val[i], 16, 38);
    small_unit[i] = label(c, &f_text16, C_DIM, "");
    lv_obj_set_y(small_unit[i], 57);
  }

  for (int i = 0; i < FANS; i++) {
    lv_obj_t *c = box(page[1], 0, i * 112, 768, 100, C_CARD, 10);
    fan_icon[i] = icon(c, &img_fan52, 14, 24, C_TEAL);
    fan_name[i] = label(c, &f_bold22, C_TEXT, "");
    lv_obj_set_pos(fan_name[i], 80, 22);
    fan_rpm[i] = label(c, &f_text16, C_DIM, "");
    lv_obj_set_pos(fan_rpm[i], 80, 54);
    lv_obj_t *m = button(c, 184, 18, 64, 64, C_BTN, on_minus, i);
    lv_obj_center(label(m, &f_bold26, C_TEXT, "−"));
    for (int k = 0; k < 10; k++) {
      lv_obj_t *hit = button(c, 256 + k * 32, 18, 32, 64, C_CARD, on_seg, i * 100 + k);
      fan_seg[i][k] = box(hit, 4, 10, 24, 44, C_BTN, 4);
    }
    lv_obj_t *p = button(c, 584, 18, 64, 64, C_BTN, on_plus, i);
    lv_obj_center(label(p, &f_bold26, C_TEXT, "+"));
    fan_pct[i] = label(c, &f_bold26, C_TEXT, "");
    lv_obj_align(fan_pct[i], LV_ALIGN_RIGHT_MID, -20, 0);
  }

  for (int i = 0; i < PROFILES; i++) {
    prof_btn[i] = button(scr, 16 + i * 259, 408, 250, 56, C_BTN, on_profile, i);
    prof_lbl[i] = label(prof_btn[i], &f_bold18, C_TEXT, "");
    lv_obj_center(prof_lbl[i]);
  }
  select_tab(0);
  lv_timer_create(on_spin, 40, nullptr);
}

// ---- PC -> panel ----
static float num(JsonVariantConst v) { return v.is<float>() ? v.as<float>() : NAN; }

static void set_slot(int i, const char *l, const char *u, float warn, int dec, int f, float lo, float hi) {
  Slot &s = slot[i];
  copy(s.label, sizeof s.label, l);
  copy(s.unit, sizeof s.unit, u);
  s.warn = warn; s.dec = dec; s.fan = f; s.lo = lo; s.hi = hi; s.value = NAN;
}
static void defaults() {
  set_slot(0, "CPU", "°C", 80, 0, 1, 30, 95);
  set_slot(1, "GPU", "°C", 80, 0, 2, 30, 95);
  set_slot(2, "FPS", "", NAN, 0, -1, 0, 100);
  set_slot(3, "1% low", "", NAN, 0, -1, 0, 100);
  set_slot(4, "VRAM", "GB", NAN, 1, -1, 0, 100);
  set_slot(5, "Wentylator TOP", "RPM", NAN, 0, -1, 0, 100);
  const char *ids[FANS] = {"top", "cpu", "gpu"}, *names[FANS] = {"TOP", "CPU", "GPU"};
  const int mins[FANS] = {20, 20, 30};
  for (int i = 0; i < FANS; i++) {
    memset(&fan[i], 0, sizeof fan[i]);
    copy(fan[i].id, sizeof fan[i].id, ids[i]);
    copy(fan[i].name, sizeof fan[i].name, names[i]);
    fan[i].min = mins[i];
    fan[i].pending = -1;
  }
  const char *pid[PROFILES] = {"cichy", "balans", "turbo"}, *pn[PROFILES] = {"Cichy", "Balans", "Turbo"};
  for (int i = 0; i < PROFILES; i++) {
    copy(profile[i].id, sizeof profile[i].id, pid[i]);
    copy(profile[i].name, sizeof profile[i].name, pn[i]);
  }
}
static void on_layout(JsonDocument &d) {
  int i = 0;
  for (JsonObjectConst s : d["slots"].as<JsonArrayConst>()) {
    if (i >= SLOTS) break;
    set_slot(i, s["label"] | "", s["unit"] | "", num(s["warn"]), clampi(s["dec"] | 0, 0, 2), s["fan"] | -1, s["min"] | 0.0f, s["max"] | 100.0f);
    i++;
  }
  if (i) hist_n[0] = hist_n[1] = 0;
  i = 0;
  for (JsonObjectConst f : d["fans"].as<JsonArrayConst>()) {
    if (i >= FANS) break;
    copy(fan[i].id, sizeof fan[i].id, f["id"]);
    copy(fan[i].name, sizeof fan[i].name, f["name"]);
    fan[i].min = clampi(f["min"] | 20, 0, 100);
    i++;
  }
  i = 0;
  for (JsonObjectConst p : d["profiles"].as<JsonArrayConst>()) {
    if (i >= PROFILES) break;
    copy(profile[i].id, sizeof profile[i].id, p["id"]);
    copy(profile[i].name, sizeof profile[i].name, p["name"]);
    i++;
  }
  have_layout = true;
}
static void on_data(JsonDocument &d) {
  JsonArrayConst v = d["v"];
  for (int i = 0; i < SLOTS; i++) slot[i].value = num(v[i]);
  for (int i = 0; i < 2; i++) {
    load_pct[i] = num(d["load"][i]);
    if (isnan(slot[i].value)) continue;
    if (hist_n[i] == HIST) { memmove(hist[i], hist[i] + 1, sizeof(float) * (HIST - 1)); hist_n[i]--; }
    hist[i][hist_n[i]++] = slot[i].value;
    lv_obj_invalidate(hero_chart[i]);
  }
  JsonArrayConst f = d["fans"];
  for (int i = 0; i < FANS; i++) {
    fan[i].pct = clampi(f[i][0] | 0, 0, 100);
    fan[i].rpm = f[i][1] | 0;
    if (fan[i].pending == fan[i].pct) fan[i].pending = -1;
  }
  copy(cur_profile, sizeof cur_profile, d["profile"] | "");
  manual_mode = d["manual"] | false;
  copy(alarm_name, sizeof alarm_name, d["alarm"] | "");
  last_data = now_ms;
  linked = true;
}

void panel_receive(const char *line, uint32_t now) {
  now_ms = now;
  JsonDocument d;
  if (deserializeJson(d, line)) return;   // uszkodzona linia: pomijamy
  const char *t = d["t"] | "";
  if (!strcmp(t, "layout")) on_layout(d);
  else if (!strcmp(t, "data")) on_data(d);
  else return;
  refresh();
}

static void hello() {
  send_line("{\"t\":\"hello\",\"fw\":\"1.1\",\"w\":800,\"h\":480}");
  last_hello = now_ms;
}

void panel_begin(void (*send)(const char *), uint32_t now) {
  send_line = send;
  now_ms = now;
  defaults();
  build();
  refresh();
  hello();
}

void panel_tick(uint32_t now) {
  now_ms = now;
  bool dirty = false;
  if (linked && now - last_data > LINK_TIMEOUT) {
    linked = false;
    hist_n[0] = hist_n[1] = 0;
    for (int i = 0; i < FANS; i++) fan[i].pending = -1;
    for (int i = 0; i < 2; i++) lv_obj_invalidate(hero_chart[i]);
    dirty = true;
  }
  for (int i = 0; i < FANS; i++)
    if (fan[i].pending >= 0 && now - fan[i].pending_at > CONFIRM_TIMEOUT) { fan[i].pending = -1; dirty = true; }
  if ((!linked || !have_layout) && now - last_hello > HELLO_PERIOD) hello();
  if (dirty) refresh();
}
