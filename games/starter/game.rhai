fn player_tick(g, me) {
  me.vx = (held("right") - held("left")) * me.speed;
  if pressed("jump") && me.grounded { me.vy = me.jump; }
  if me.y < -6.0 { sound("fall"); lose("fell"); }
}

fn coin_tick(g, me) {
  me.turn += 3.0;
}

fn coin_touch(g, me, other) {
  if other.kind == "player" { g.score += 1; sound("ping"); burst(me); remove(me); }
}

fn door_touch(g, me, other) {
  if other.kind == "player" && g.score >= g.need { sound("win"); win(); }
}
