// Roll to every gem, then to the green ring.

fn marble_tick(g, me) {
  let x = held("right") - held("left");
  let z = held("down") - held("up");
  me.vx = toward(me.vx, x * me.top, me.push / 60);
  me.vz = toward(me.vz, z * me.top, me.push / 60);
  if me.y < -5 { sound("fall"); shake(0.4); lose("rolled off"); }
}

fn marble_touch(g, me, other) {
  if other.kind == "gem" { g.gems += 1; sound("gem"); burst(other); flash(me); remove(other); }
  if other.kind == "goal" && g.gems >= g.need { sound("goal"); burst(other); win("All gems, no scratch."); }
  if other.kind == "sweeper" {
    if tick() - me.bumped > 20 { sound("bump"); shake(0.15); }
    me.bumped = tick();
    me.vx = if me.x > other.x { 4.0 } else { -4.0 };
  }
}

fn gem_tick(g, me) { me.turn += 2.0; }
fn sweeper_start(g, me) { me.home = me.x; }
fn sweeper_tick(g, me) { me.vx = cos(tick() / 45.0) * me.speed; }
