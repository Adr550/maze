use raylib::prelude::*;
use std::f32::consts::PI;

// Size in pixels of each character cell from the maze.txt grid
const CELL_SIZE: i32 = 24;

// Field of view of the vision cone / 3D projection, in degrees.
const FOV_DEG: f32 = 60.0;

// How many columns the pseudo-3D view is split into. High = smooth walls
// (Wolfenstein/DOOM style) instead of a chunky staircase look.
const NUM_RENDER_RAYS: usize = 160;

// How many of those rays we also draw on the top-down minimap, so it
// doesn't turn into a solid yellow fan. Evenly sampled from the render rays.
const NUM_MINIMAP_RAYS: usize = 9;

// How fast the player turns, in degrees/second.
const ROT_SPEED_DEG: f32 = 120.0;

// How fast the player walks, in pixels/second.
const MOVE_SPEED: f32 = 80.0;

// Rough collision radius for the player, in pixels.
const PLAYER_RADIUS: f32 = 6.0;

// Step size used when marching a ray forward to find a wall, in pixels.
const RAY_STEP: f32 = 2.0;

// Height, in pixels, reserved at the bottom of the window for the pseudo-3D strip.
const VIEW_HEIGHT: i32 = 220;

// Embedded at compile time from src/maze.txt, so it always works
// no matter where the binary is run from.
const RAW_MAZE: &str = include_str!("maze.txt");

/// Is the character at grid[row][col] a wall (blocks the ray / the player)?
fn is_wall(grid: &[Vec<char>], row: i32, col: i32) -> bool {
    if row < 0 || col < 0 {
        return true; // out of bounds counts as a wall
    }
    let (row, col) = (row as usize, col as usize);
    match grid.get(row).and_then(|r| r.get(col)) {
        Some('+') | Some('-') | Some('|') => true,
        Some(_) => false,
        None => true, // out of bounds counts as a wall
    }
}

/// March a ray from `origin` at `angle` (radians) until it hits a wall cell.
/// Returns (hit_point, distance_in_pixels, hit_char).
fn cast_ray(
    grid: &[Vec<char>],
    origin: Vector2,
    angle: f32,
    cell_size: i32,
    max_dist: f32,
) -> (Vector2, f32, char) {
    let dir = Vector2::new(angle.cos(), angle.sin());
    let mut t = 0.0;

    while t < max_dist {
        let point = Vector2::new(origin.x + dir.x * t, origin.y + dir.y * t);
        let col = (point.x as i32) / cell_size;
        let row = (point.y as i32) / cell_size;

        if is_wall(grid, row, col) {
            let ch = grid
                .get(row.max(0) as usize)
                .and_then(|r| r.get(col.max(0) as usize))
                .copied()
                .unwrap_or('+');
            return (point, t, ch);
        }

        t += RAY_STEP;
    }

    let end = Vector2::new(origin.x + dir.x * max_dist, origin.y + dir.y * max_dist);
    (end, max_dist, ' ')
}

/// Can the player stand at `pos` without overlapping a wall?
/// Samples a small ring of points around `pos` so corners can't be clipped through.
fn can_move(grid: &[Vec<char>], pos: Vector2, cell_size: i32, radius: f32) -> bool {
    let offsets = [
        Vector2::new(radius, 0.0),
        Vector2::new(-radius, 0.0),
        Vector2::new(0.0, radius),
        Vector2::new(0.0, -radius),
    ];
    for off in offsets {
        let p = Vector2::new(pos.x + off.x, pos.y + off.y);
        let col = (p.x as i32) / cell_size;
        let row = (p.y as i32) / cell_size;
        if is_wall(grid, row, col) {
            return false;
        }
    }
    true
}

/// Linearly interpolate between two colors. t=0 -> a, t=1 -> b.
fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::new(
        (a.r as f32 + (b.r as f32 - a.r as f32) * t) as u8,
        (a.g as f32 + (b.g as f32 - a.g as f32) * t) as u8,
        (a.b as f32 + (b.b as f32 - a.b as f32) * t) as u8,
        255,
    )
}

fn main() {
    // ---- Parse the maze ----
    let grid: Vec<Vec<char>> = RAW_MAZE
        .lines()
        .filter(|line| {
            !line.trim().is_empty()
                && line
                    .chars()
                    .all(|c| matches!(c, '+' | '-' | '|' | ' ' | '*' | 'B' | 'F'))
        })
        .map(|line| line.chars().collect())
        .collect();

    let rows = grid.len();
    let cols = grid.iter().map(|r| r.len()).max().unwrap_or(0);

    let map_width = (cols as i32 * CELL_SIZE).max(200);
    let map_height = (rows as i32 * CELL_SIZE).max(200);

    let window_width = map_width;
    let window_height = map_height + VIEW_HEIGHT + 40; // + gap + HUD text

    // Find the player's spawn point ('B').
    let mut player_pos = Vector2::new(CELL_SIZE as f32 / 2.0, CELL_SIZE as f32 / 2.0);
    'search: for (y, row) in grid.iter().enumerate() {
        for (x, &ch) in row.iter().enumerate() {
            if ch == 'B' {
                player_pos = Vector2::new(
                    x as f32 * CELL_SIZE as f32 + CELL_SIZE as f32 / 2.0,
                    y as f32 * CELL_SIZE as f32 + CELL_SIZE as f32 / 2.0,
                );
                break 'search;
            }
        }
    }

    let max_dist = ((map_width * map_width + map_height * map_height) as f32).sqrt();

    // ---- Window / raylib setup ----
    let (mut rl, thread) = raylib::init()
        .size(window_width, window_height)
        .title("Maze - Rust + raylib")
        .build();

    rl.set_target_fps(60);

    // ---- Colors ----
    let color_floor: Color = Color::new(18, 18, 20, 255);
    let color_wall: Color = Color::new(210, 170, 90, 255);
    let color_wall_ns: Color = Color::new(210, 170, 90, 255); // '|' hit - full brightness
    let color_wall_ew: Color = Color::new(165, 130, 65, 255); // '-' hit - dimmer, classic raycaster look
    let color_corner: Color = Color::new(130, 100, 45, 255);
    let color_spawn: Color = Color::new(60, 200, 120, 255);
    let color_finish: Color = Color::new(0, 0, 0, 255);
    let color_ray: Color = Color::new(255, 230, 80, 255);
    let color_ray_dim: Color = Color::new(255, 230, 80, 90);
    let color_ceiling: Color = Color::new(35, 35, 45, 255);
    let color_ground: Color = Color::new(45, 40, 30, 255);

    let half_fov = (FOV_DEG / 2.0).to_radians();

    let mut facing: f32 = 0.0; // radians, 0 = pointing right

    while !rl.window_should_close() {
        let dt = rl.get_frame_time();

        // ---- Turning: LEFT/RIGHT arrows ----
        let rot_speed = ROT_SPEED_DEG.to_radians();
        if rl.is_key_down(KeyboardKey::KEY_RIGHT) {
            facing += rot_speed * dt;
        }
        if rl.is_key_down(KeyboardKey::KEY_LEFT) {
            facing -= rot_speed * dt;
        }
        facing = facing.rem_euclid(2.0 * PI);

        // ---- Movement: WASD, forward/back + strafe, with wall collision ----
        let forward = Vector2::new(facing.cos(), facing.sin());
        let strafe = Vector2::new(-facing.sin(), facing.cos());
        let mut move_dir = Vector2::new(0.0, 0.0);

        if rl.is_key_down(KeyboardKey::KEY_W) {
            move_dir.x += forward.x;
            move_dir.y += forward.y;
        }
        if rl.is_key_down(KeyboardKey::KEY_S) {
            move_dir.x -= forward.x;
            move_dir.y -= forward.y;
        }
        if rl.is_key_down(KeyboardKey::KEY_D) {
            move_dir.x += strafe.x;
            move_dir.y += strafe.y;
        }
        if rl.is_key_down(KeyboardKey::KEY_A) {
            move_dir.x -= strafe.x;
            move_dir.y -= strafe.y;
        }

        let len = (move_dir.x * move_dir.x + move_dir.y * move_dir.y).sqrt();
        if len > 0.0001 {
            move_dir.x /= len;
            move_dir.y /= len;

            let step = MOVE_SPEED * dt;
            // Slide along walls: try each axis independently.
            let try_x = Vector2::new(player_pos.x + move_dir.x * step, player_pos.y);
            if can_move(&grid, try_x, CELL_SIZE, PLAYER_RADIUS) {
                player_pos.x = try_x.x;
            }
            let try_y = Vector2::new(player_pos.x, player_pos.y + move_dir.y * step);
            if can_move(&grid, try_y, CELL_SIZE, PLAYER_RADIUS) {
                player_pos.y = try_y.y;
            }
        }

        // ---- Cast NUM_RENDER_RAYS rays evenly spread across the FOV ----
        let mut hits = [Vector2::new(0.0, 0.0); NUM_RENDER_RAYS];
        let mut dists = [0.0f32; NUM_RENDER_RAYS];
        let mut hit_chars = [' '; NUM_RENDER_RAYS];
        for i in 0..NUM_RENDER_RAYS {
            let t = i as f32 / (NUM_RENDER_RAYS as f32 - 1.0); // 0.0 .. 1.0
            let angle = facing - half_fov + t * FOV_DEG.to_radians();
            let (hit, dist, ch) = cast_ray(&grid, player_pos, angle, CELL_SIZE, max_dist);
            hits[i] = hit;
            dists[i] = dist;
            hit_chars[i] = ch;
        }

        let mut d = rl.begin_drawing(&thread);
        d.clear_background(Color::new(10, 10, 12, 255));

        // ================= TOP-DOWN MAP =================
        for (y, row) in grid.iter().enumerate() {
            for (x, &ch) in row.iter().enumerate() {
                let px = x as i32 * CELL_SIZE;
                let py = y as i32 * CELL_SIZE;

                let color = match ch {
                    '+' => Some(color_corner),
                    '-' | '|' => Some(color_wall),
                    'B' => Some(color_spawn),
                    'F' => Some(color_finish),
                    _ => None,
                };

                if let Some(c) = color {
                    d.draw_rectangle(px, py, CELL_SIZE, CELL_SIZE, c);
                    if ch == 'F' {
                        d.draw_rectangle_lines(px, py, CELL_SIZE, CELL_SIZE, color_wall);
                    }
                } else {
                    d.draw_rectangle(px, py, CELL_SIZE, CELL_SIZE, color_floor);
                }
            }
        }

        // Draw a sparse subset of rays on the minimap: outer ones dim, center bright.
        let minimap_center = NUM_MINIMAP_RAYS / 2;
        for m in 0..NUM_MINIMAP_RAYS {
            let i = m * (NUM_RENDER_RAYS - 1) / (NUM_MINIMAP_RAYS - 1);
            let c = if m == minimap_center { color_ray } else { color_ray_dim };
            d.draw_line_v(player_pos, hits[i], c);
            d.draw_circle_v(hits[i], 3.0, c);
        }
        d.draw_circle_v(player_pos, PLAYER_RADIUS, Color::WHITE);

        // ================= PSEUDO-3D VIEW =================
        let view_top = map_height + 10;
        let col_width = (window_width as f32 / NUM_RENDER_RAYS as f32).max(1.0);

        // ceiling / ground split
        d.draw_rectangle(0, view_top, window_width, VIEW_HEIGHT / 2, color_ceiling);
        d.draw_rectangle(
            0,
            view_top + VIEW_HEIGHT / 2,
            window_width,
            VIEW_HEIGHT - VIEW_HEIGHT / 2,
            color_ground,
        );

        // Perspective projection distance, so a wall 1 cell away roughly fills the strip.
        let proj_dist = (VIEW_HEIGHT as f32 / 2.0) / half_fov.tan();

        for i in 0..NUM_RENDER_RAYS {
            let t = i as f32 / (NUM_RENDER_RAYS as f32 - 1.0);
            let ray_angle = facing - half_fov + t * FOV_DEG.to_radians();

            // Fish-eye correction: project the distance onto the player's facing direction.
            let corrected = (dists[i] * (ray_angle - facing).cos()).max(1.0);

            let mut col_height = (CELL_SIZE as f32 * proj_dist) / corrected;
            col_height = col_height.clamp(2.0, VIEW_HEIGHT as f32);

            let col_x = (i as f32 * col_width) as i32;
            let col_y = view_top + (VIEW_HEIGHT as f32 / 2.0 - col_height / 2.0) as i32;

            // Wolfenstein-style shading: N/S walls ('|') vs E/W walls ('-') get a
            // different base tone, then both darken further with distance.
            let base = match hit_chars[i] {
                '|' => color_wall_ns,
                '-' => color_wall_ew,
                _ => color_wall,
            };
            let shade_t = (corrected / max_dist).clamp(0.0, 1.0);
            let col_color = lerp_color(base, color_floor, shade_t);

            d.draw_rectangle(col_x, col_y, col_width.ceil() as i32, col_height as i32, col_color);
        }

        // ================= HUD =================
        let hud_text = format!(
            "pos: ({:5.1}, {:5.1})   facing: {:5.1} deg   [WASD move, LEFT/RIGHT turn]",
            player_pos.x, player_pos.y, facing.to_degrees()
        );
        d.draw_text(&hud_text, 10, window_height - 24, 16, Color::RAYWHITE);
    }
}