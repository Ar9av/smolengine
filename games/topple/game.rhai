// Bring every crown to the ground with six balls.

fn cannon_tick(g, me) {
  g.angle += (held("up") - held("down")) * 0.5;
  if g.angle > 80 { g.angle = 80.0; }
  if g.angle < 0 { g.angle = 0.0; }
  if pressed("fire") && g.shots > 0 {
    let b = create("ball", me.x, me.y + 0.8, 0);
    b.vx = cos(rad(g.angle)) * me.power;
    b.vy = sin(rad(g.angle)) * me.power;
    g.shots -= 1; g.wait = 0;
    sound("fire"); squash(me, 0.6); shake(0.3); burst(b);
  }
  if g.left == 0 { sound("win"); win("And {shots} balls left."); }
  // The last ball gets six seconds to finish its work.
  if g.shots == 0 { g.wait += 1; }
  if g.wait > 360 { sound("lost"); lose("out of balls"); }
}

fn rad(degrees) { degrees * PI() / 180 }

// Dots show the first part of the way that a ball will fly.
fn dot_tick(g, me) {
  let c = nearest(me, "cannon");
  let t = me.n * 0.1;
  me.x = c.x + cos(rad(g.angle)) * c.power * t;
  me.y = c.y + 0.8 + sin(rad(g.angle)) * c.power * t - 7 * t * t;
}

fn ball_tick(g, me) { me.age += 1; if me.age > 480 { burst(me); remove(me); } }

fn crown_touch(g, me, other) {
  if other.kind == "ground" { g.left -= 1; sound("crown"); burst(me); flash(me); remove(me); }
}
