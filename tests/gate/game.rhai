// 1. Coin
fn coin_touch(g, me, other) {
  if other.kind == "player" {
    g.score += 1;
    sound("ping");
    remove(me);
  }
}

// 2. Patrol: keep the current direction, turn at the ends
fn guard_tick(g, me) {
  let dir = if me.vx < 0.0 { -1.0 } else { 1.0 };
  if me.x >= 3.0 { dir = -1.0; }
  if me.x <= -3.0 { dir = 1.0; }
  me.vx = dir * me.speed;
}

// 3. Spikes: the wait is kept on the player, so two spikes at once still cost 1 hp
fn spikes_touch(g, me, other) {
  if other.kind == "player" && tick() >= other.safe_until {
    other.hp -= 1;
    other.safe_until = tick() + 60;
    if other.hp <= 0 { lose("spikes"); }
  }
}

// 4. Gate
fn gate_start(g, me) {
  me.start_y = me.y;
}

fn gate_tick(g, me) {
  me.vy = 0.0;
  // once it has begun to rise it carries on, whatever the score does
  if g.score >= me.need || me.y > me.start_y {
    let speed_to_top = (me.start_y + 3.0 - me.y) * 60.0; // would arrive in one tick
    me.vy = if speed_to_top < 2.0 { speed_to_top } else { 2.0 };
  }
}

// 5. Nest
fn nest_tick(g, me) {
  me.timer += 1;
  if me.timer >= 90 {
    me.timer = 0;
    if count("bat") < 3 { create("bat", me.x, me.y, me.z); }
  }
}
