// Interfejs panelu: niezalezny od sprzetu, dziala tak samo na ESP32 i w tescie na PC.
#pragma once
#include <stdint.h>

// Tworzy ekran. send dostaje gotowa linie JSON (bez znaku konca linii).
void panel_begin(void (*send)(const char *line), uint32_t now_ms);
// Jedna linia JSON odebrana z PC.
void panel_receive(const char *line, uint32_t now_ms);
// Wolac regularnie: pilnuje utraty polaczenia i niepotwierdzonych zmian.
void panel_tick(uint32_t now_ms);
