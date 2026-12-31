// Things fall onto shapes whose corners are worked out. They must end in the same places on every computer.
fn player_tick(g, me) { me.vx = -3 * held("left"); }
fn ball_tick(g, me) { if tick() > 60 && me.y > g.high { g.high = me.y; } }
