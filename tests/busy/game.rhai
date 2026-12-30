// 500 things that all think, move and bump. It measures speed, and shows whether two machines agree exactly.
fn maker_start(g, me) {
  for i in 0..430 { create("mote", random() * 40 - 20, 0.5 + random() * 3, random() * 40 - 20); }
  for i in 0..40 { create("ball", random() * 8 - 4, 3 + i * 0.7, random() * 8 - 4); }
  for i in 0..27 { create("crate", (i % 3) - 1.0, 0.5 + (i / 3) * 0.9, 3.0); }
}

fn hero_tick(g, me) {
  me.vx = (held("right") - held("left")) * 5;
  if pressed("jump") && me.grounded { me.vy = 8; }
}

fn lift_tick(g, me) {
  me.vy = cos(tick() / 40.0);
}

fn mote_start(g, me) { me.home = me.y; }

fn mote_tick(g, me) {
  let push = sin(tick() / 10.0 + me.x) * 0.5;
  me.vy = push + (me.home - me.y);
  me.turn += 2.0;
  if me.hp <= 0 { me.hp = 3; me.x = random() * 40 - 20; }
}

fn mote_touch(g, me, other) {
  if other.kind != "floor" && other.kind != "mote" { me.hp -= 1; g.hits += 1; }
}
