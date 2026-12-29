#[allow(dead_code)]
struct Particle { x: f32, y: f32, z: f32, dx: f32, dy: f32, dz: f32, life: f32, size: f32, r: f32, g: f32, b: f32, spin: f32 }
fn main() {
    let mut ps: Vec<Particle> = Vec::new();
    for i in 0..1000000 {
        let k = (i % 1000) as f32;
        ps.push(Particle { x: k, y: 0.0, z: 1.0, dx: k * 0.01, dy: 1.0, dz: 0.5, life: 5.0, size: 1.0, r: 1.0, g: 0.5, b: 0.2, spin: 0.0 });
    }
    for _ in 0..100 {
        for p in &mut ps {
            p.x += p.dx * 0.016;
            p.y += p.dy * 0.016;
            p.life -= 0.016;
        }
    }
    println!("{:?} {:?} {:?}", ps[999].x, ps[5].y, ps[7].life);
}
