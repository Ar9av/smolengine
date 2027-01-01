fn car_tick(g, me) {
  drive(me, held("gas") - held("back"), held("left") - held("right"));
}

fn post_start(g, me) {
  let sail = create("sail", me.x, me.y + 2, me.z + 0.5);
  join(sail, me, "hinge z");
  motor(sail, 90);
  let last = me;
  for i in 1..6 {
    let one = create("link", me.x + 1, me.y - i * 0.6 + 2, me.z - 1);
    if i == 1 { join(one, last, "ball", me.x, me.y + 2, me.z - 1); } else { join(one, last, "rope 0.7"); }
    last = one;
  }
}

fn wall_tick(g, me) {
  if pressed("fire") {
    for t in blast(me, 12, 15) { if t.kind == "crate" { g.hits += 1; } }
    shatter(me, "brick");
  }
}

fn hunter_start(g, me) { after(me, 1.5, "wake"); }

fn hunter_wake(g, me) {
  me.woke += 1;
  me.prey = nearest(me, "crate");
  after(me, 4, "wake");
}

fn hunter_tick(g, me) {
  if me.prey == () { return; }
  route(me, me.prey, 5);
  if distance(me, me.prey) < 1.5 && sees(me, me.prey) { me.met.push(me.prey); me.prey = (); }
  if every(0.5) && me.met.len() > 1 { me.met.remove(0); }
}
