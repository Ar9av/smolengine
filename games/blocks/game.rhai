// Fill whole rows. The well is 6 wide and 12 high; `row` 0 is the lowest.

// Where the four parts of a shape are, seen from its middle.
fn parts(shape, spin) {
  let p = switch shape {
    0 => [[0, 0], [1, 0], [0, 1], [1, 1]],
    1 => [[-1, 0], [0, 0], [1, 0], [2, 0]],
    2 => [[-1, 0], [0, 0], [1, 0], [0, 1]],
    3 => [[-1, 0], [0, 0], [1, 0], [1, 1]],
    _ => [[-1, 0], [0, 0], [1, 0], [-1, 1]],
  };
  // The square looks the same however it is turned.
  if shape == 0 { return p; }
  for i in 0..spin { for n in 0..4 { p[n] = [p[n][1], -p[n][0]]; } }
  p
}

fn free(shape, spin, col, row) {
  for p in parts(shape, spin) {
    let x = col + p[0];
    let y = row + p[1];
    if x < 0 || x > 5 || y < 0 { return false; }
    for c in all("cell") { if c.col == x && c.row == y { return false; } }
  }
  true
}

fn eye_start(g, me) { next(g); }

fn next(g) {
  g.shape = (random() * 5).to_int();
  g.spin = 0; g.col = 2; g.row = 11; g.wait = 0;
  if !free(g.shape, 0, g.col, g.row) { sound("lost"); shake(0.4); lose("the well is full"); }
}

fn eye_tick(g, me) {
  let side = 0;
  if pressed("left") { side -= 1; }
  if pressed("right") { side += 1; }
  if side != 0 && free(g.shape, g.spin, g.col + side, g.row) { g.col += side; }
  if pressed("turn") && free(g.shape, (g.spin + 1) % 4, g.col, g.row) { g.spin = (g.spin + 1) % 4; sound("turn"); }
  if pressed("drop") {
    while free(g.shape, g.spin, g.col, g.row - 1) { g.row -= 1; }
    land(g);
    return;
  }
  g.wait += if held("down") == 1 { 8 } else { 1 };
  if g.wait < g.pace { return; }
  g.wait = 0;
  if free(g.shape, g.spin, g.col, g.row - 1) { g.row -= 1; } else { land(g); }
}

fn land(g) {
  for p in parts(g.shape, g.spin) {
    let c = create("cell", g.col + p[0], g.row + p[1], 0);
    c.col = g.col + p[0]; c.row = g.row + p[1];
    squash(c, 0.8);
  }
  sound("set");
  let row = 0;
  while row < 14 {
    let full = [];
    for c in all("cell") { if c.row == row { full.push(c); } }
    if full.len() < 6 { row += 1; continue; }
    for c in full { burst(c); remove(c); }
    for c in all("cell") { if c.row > row { c.row -= 1; } }
    g.lines += 1;
    sound("line"); shake(0.15);
  }
  if g.lines >= g.need { sound("win"); win("The well is clear."); } else { next(g); }
}

fn cell_tick(g, me) { me.x = me.col; me.y = toward(me.y, me.row, 0.25); }

fn part_tick(g, me) {
  let p = parts(g.shape, g.spin)[me.n];
  me.x = g.col + p[0];
  me.y = g.row + p[1];
}
