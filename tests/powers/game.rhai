// A little of all that pushes, holds, looks and talks. tests/games.rs compares how it ends on every computer.
fn door_start(g, me) { join(me, nearest(me, "post"), "hinge y -100 100", -20, 2, 0); }
fn door_tick(g, me) {
  if tick() == 30 { motor(me, 90, "to"); }
  if tick() == 300 { motor(me, -45, "to"); }
}
fn lamp_start(g, me) { join(me, nearest(me, "post"), "ball 40", -20, 9.5, 8); }

fn plank_start(g, me) {
  let posts = all("post");
  join(me, if me.x < 14 { posts[2] } else if me.x > 14 { posts[3] } else { nearest(me, "plank") }, "weld break 400");
  if me.x > 14 { join(me, all("plank")[1], "hinge z -20 20 break 400", 14.5, 6, 0); }
}
fn plank_break(g, me, other) { g.breaks += 1; burst(me); }
fn floor_tick(g, me) { if tick() == 100 { create("weight", 14, 12, 0); } }
fn brick_start(g, me) { for b in around(me, 0.6, "brick") { if b.y < me.y { join(me, b, "weld break 300"); } } }
fn brick_break(g, me, other) { g.breaks += 100; }

fn bomb_tick(g, me) {
  if tick() == 200 {
    for hit in blast(me, 6, 25) { tell(hit, "hurt", 5); }
    tell(all("guard")[1], "hurt", 5);
    noise(me, 25);
    remove(me);
  }
}

fn table_tick(g, me) { me.turn += 1; me.vy = sin(tick() / 30.0); }

fn swimmer_tick(g, me) {
  if depth(me) > 0 { me.vy = 1; }
  g.swum = me.x;
}

fn rocket_tick(g, me) {
  if tick() < 90 { push(me, 0.3, 8, sin(tick() / 9.0)); }
  g.highest = max(g.highest, me.y);
}

// It walks around the wall, runs to what it hears, and then walks on.
fn guard_walk(g, me) {
  if tick() > 0 { route(me, 0, 0, me.end, 5); }
  if abs(me.x) + abs(me.z - me.end) < 1 { me.end = -me.end; g.rounds += 1; }
}
fn guard_hunt(g, me) {
  if !route(me, me.x0, 0, me.z0, 6) || abs(me.x - me.x0) + abs(me.z - me.z0) < 1.5 {
    tell(me, "hurt", 1);
    tell(me, "calm");
  }
}
fn guard_calm(g, me) { me.state = "walk"; }
fn guard_hear(g, me, other) {
  if me.state == "" { return; }
  me.x0 = other.x; me.z0 = other.z; me.state = "hunt";
  g.heard += 1;
}
fn guard_hurt(g, me, much) { me.hp -= much; g.hurt += much; }
fn guard_tick(g, me) {
  if me.state == "" { return; }
  let hit = probe(me, sin(tick() / 20.0) * 30, -3, cos(tick() / 20.0) * 30);
  if hit != () { g.seen += hit.distance + hit.normal.x + hit.normal.z + hit.y; if hit.thing.kind == "wall" { g.near += 1; } }
  for other in around(me, 9) { g.seen += distance(me, other); }
}
