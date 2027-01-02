// What a stone takes, after armor.
fn harm(speed, armor) {
    let raw = speed * 1.0;
    raw - armor
}

fn hurt(who, much) {
    who.hp -= much;
}

fn player_tick(g, me) {
    me.vx = (held("right") - held("left")) * 3.0;
}

fn stone_tick(g, me) {
    me.vy = -me.fall;
    if me.y < 0.2 {
        g.score += 1;
        remove(me);
    }
}

fn stone_touch(g, me, other) {
    if other.kind != "player" { return; }
    g.hits += 1;
    let much = harm(me.fall, other.armor);
    hurt(other, much);
    remove(me);
}
