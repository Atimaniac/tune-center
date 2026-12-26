// Ekran Tune Center na Pip-Boya 3000 Mk V (Espruino). Działa tylko w pamięci RAM.
// Program (pipboy/mod.rs) dokleja na końcu tablicę napisów T i wywołuje funkcję, a potem co sekundę
// tc({f:FPS, l:1% low, c:[temp,użycie], g:[temp,użycie], k:[[opis,wartość],...] karta,
//   s:[[opis,wartość],...] system, b:[trzy napisy stopki], m:komunikat zamiast stopki,
//   p:[[profil,aktywny],...], w:[[wentylator,procent,najmniej],...]}).
// Pola p i w są tylko przy włączonym sterowaniu; bez nich nie ma czwartej zakładki.
// Górne pokrętło: zakładka. Wciśnięcie lewego pokrętła: powrót do menu Pip-Boya.
// Przy sterowaniu lewe pokrętło przenosi na zakładkę STEROWANIE i wybiera tam pozycję,
// a wyjście do menu jest na końcu listy. Do programu idą linie TC!P<nr> (profil),
// TC!F<nr>,<procent> (wentylator) i TC!B (przycisk PLAY).
// Komentarze tylko w osobnych liniach: program je usuwa i skleja resztę w jedną linię.
(function (T) {
  if (Pip.removeSubmenu) Pip.removeSubmenu();
  delete Pip.removeSubmenu;
  if (Pip.remove) Pip.remove();
  delete Pip.remove;

  let G = Graphics.createArrayBuffer(400, 300, 2, {
    msb: true,
    buffer: E.toArrayBuffer(E.memoryArea(0x10000000 + 32768, 30000)),
  });
  let D, page = 0, last = 0, stale = true, timer, leaving;
  let sel = 0, edit, held = true, odd = false;
  // Rysowanie trwa ok. 0,1 s, więc zmiany tylko je zamawiają: po serii ruchów pokrętła jest jedno.
  let dirty = false;
  const HOT = 80;

  function flip() { Pip.blitImage(G, 40, 11); }
  function num(v) { return v === undefined || v === null ? "--" : "" + Math.round(v); }
  function control() { return !!(D && D.p); }
  function header() {
    let four = control();
    T.slice(0, four ? 4 : 3).forEach(function (t, i) {
      let x = four ? [52, 122, 206, 314][i] : 90 + i * 110, w = t.length * (four ? 5 : 6) + 8;
      G.setColor(i == page ? 3 : 1);
      if (four) G.setFontMonofonto18(); else G.setFontMonofonto23();
      G.setFontAlign(0, 0).drawString(t, x, 24);
      if (i == page) {
        G.setColor(2).fillRect(24, 40, x - w, 41).fillRect(x + w, 40, 376, 41);
        G.fillRect(x - w, 24, x - w + 1, 41).fillRect(x + w - 1, 24, x + w, 41);
        G.fillRect(x - w, 24, x - w + 5, 25).fillRect(x + w - 5, 24, x + w, 25);
        G.fillRect(24, 40, 25, 50).fillRect(375, 40, 376, 50);
      }
    });
  }
  function footer() {
    let b = (D && D.b) || [];
    if (D && D.m) {
      G.setColor(3).fillRect(24, 257, 376, 281);
      G.setColor(0).setBgColor(3).setFontMonofonto18().setFontAlign(0, 0).drawString(D.m, 200, 270).setBgColor(0);
      return;
    }
    [[24, 134], [138, 288], [292, 376]].forEach(function (r, i) {
      G.setColor(1).fillRect(r[0], 257, r[1], 281);
      G.setColor(3).setFontMonofonto18().setFontAlign(0, 0).drawString(b[i] || "", (r[0] + r[1]) / 2, 270);
    });
  }
  function big(x, label, v) {
    G.setColor(2).fillRect(x, 174, x + 168, 175).fillRect(x + 167, 160, x + 168, 175);
    G.setFontMonofonto18().setFontAlign(-1, -1).drawString(label, x + 8, 48);
    if (v === undefined || v === null) G.setColor(1).fillRect(x + 54, 116, x + 114, 121);
    else G.setColor(3).setFontMonofonto96().setFontAlign(0, -1).drawString(num(v), x + 82, 71);
  }
  function part(y, label, a) {
    a = a || [];
    let hot = a[0] >= HOT, n = Math.round((a[1] || 0) / 10);
    G.setColor(3).setFontMonofonto28().setFontAlign(-1, 0).drawString(label, 28, y);
    if (hot) G.fillRect(94, y - 15, 172, y + 13).setColor(0).setBgColor(3);
    G.setFontAlign(1, 0).drawString(num(a[0]) + " C", 168, y).setBgColor(0);
    for (let i = 0; i < 10; i++) G.setColor(i < n ? 3 : 1).fillRect(190 + i * 12, y - 9, 198 + i * 12, y + 8);
    G.setColor(3).setFontAlign(1, 0).drawString(num(a[1]) + "%", 374, y);
  }
  function list(rows, hi) {
    (rows || []).slice(0, 6).forEach(function (r, n) {
      let y = 68 + n * 32, i = n != hi;
      if (!i) G.setColor(3).fillRect(28, y - 14, 372, y + 13);
      else G.setColor(1).fillRect(28, y + 14, 372, y + 14);
      G.setColor(i ? 2 : 0).setBgColor(i ? 0 : 3).setFontMonofonto23().setFontAlign(-1, 0).drawString(r[0], 38, y);
      G.setColor(i ? 3 : 0).setFontAlign(1, 0).drawString(r[1], 362, y).setBgColor(0);
    });
  }
  function items() { return D.p.concat(D.w || [], [[T[7]]]); }
  function menu() {
    let all = items();
    sel = Math.max(0, Math.min(sel, all.length - 1));
    let top = Math.max(0, Math.min(sel - 2, all.length - 6));
    list(all.slice(top, top + 6).map(function (r, i) {
      if (r.length < 3) return [r[0], r[1] ? T[6] : ""];
      return [r[0], top + i == sel && edit !== undefined ? "< " + edit + "% >" : num(r[1]) + "%"];
    }), sel - top);
  }
  function draw() {
    dirty = false;
    if (!G) return;
    G.clear();
    header();
    if (stale) {
      G.setColor(2).drawRect(60, 110, 340, 190).drawRect(61, 111, 339, 189);
      G.setColor(3).setFontMonofonto28().setFontAlign(0, 0).drawString(T[4], 200, 138);
      G.setColor(2).setFontMonofonto18().drawString(T[5], 200, 168);
    } else {
      if (page == 3) menu();
      else if (page) list(page == 1 ? D.k : D.s, 0);
      else {
        big(24, "FPS", D.f);
        big(208, "1% LOW", D.l);
        part(200, "CPU", D.c);
        part(234, "GPU", D.g);
      }
      footer();
    }
    flip();
  }
  function onKnob2(dir) {
    if (!dir) return;
    Pip.knob2Click(dir);
    let n = control() ? 4 : 3;
    page = (page + (dir > 0 ? 1 : n - 1)) % n;
    edit = undefined;
    dirty = true;
  }
  function leave() { if (!leaving) leaving = setTimeout(exit, 10); }
  function exit() {
    leaving = undefined;
    if (Pip.remove) Pip.remove();
    delete Pip.remove;
    showMainMenu();
  }
  function choose(dir) {
    let r = items()[sel];
    if (!r) return;
    if (edit !== undefined) {
      if (dir) edit = Math.max(r[2], Math.min(100, edit + (dir > 0 ? 5 : -5)));
      else {
        print("TC!F" + (sel - D.p.length) + "," + edit);
        r[1] = edit;
        edit = undefined;
      }
    } else if (dir) sel = Math.max(0, Math.min(items().length - 1, sel + (dir > 0 ? -1 : 1)));
    else if (r.length < 2) return leave();
    else if (r.length < 3) print("TC!P" + sel);
    else edit = Math.max(r[2], Math.min(100, Math.round((r[1] || 0) / 5) * 5));
    dirty = true;
  }
  function onKnob1(dir) {
    if (!control() || stale) { if (!dir) leave(); }
    else if (page == 3) choose(dir);
    else { page = 3; dirty = true; }
  }
  function play() {
    let on = !!BTN_PLAY.read();
    if (on && !held && control() && !stale && !Pip.radioOn && Pip.mode != 5) {
      Pip.kickIdleTimer();
      print("TC!B");
    }
    held = on;
  }
  function unhook() {
    if (timer) clearInterval(timer);
    if (leaving) clearTimeout(leaving);
    timer = leaving = undefined;
    Pip.removeListener("knob1", onKnob1);
    Pip.removeListener("knob2", onKnob2);
    delete global.tc;
    if (G) g.clear();
    G = D = undefined;
  }
  Pip.remove = unhook;
  // Nasłuch pokręteł mógł zniknąć (interpreter usuwa go po przerwaniu), więc jest zakładany od nowa.
  if (!Pip.sleeping) Pip.addWatches();
  g.clear();
  draw();
  Pip.on("knob1", onKnob1);
  Pip.on("knob2", onKnob2);
  global.tc = function (d) {
    D = d;
    last = getTime();
    stale = false;
    if (page == 3 && !D.p) { page = 0; edit = undefined; }
    dirty = true;
  };
  // Zamknięcie przez program, niezależnie od zakładki.
  global.tc.x = leave;
  timer = setInterval(function () {
    if (Pip.sleeping || BTN_POWER.read()) return unhook();
    play();
    if (!stale && getTime() - last > 5) { stale = true; edit = undefined; draw(); }
    else if (dirty) draw();
    else if (odd = !odd) flip();
  }, 50);
})
