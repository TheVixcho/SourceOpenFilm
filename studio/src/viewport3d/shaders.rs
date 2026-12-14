//! GLSL 330 core shaders for Deadlock stylized NPR heroes, lightmapped PBR Source 2 maps,
//! cubemap skyboxes, directional PCF shadow maps, GPU UV paint picking, particles, and AgX/post-FX.

pub(super) const MESH_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_normal;
layout(location = 2) in vec2 a_uv;
layout(location = 3) in vec4 a_joints;
layout(location = 4) in vec4 a_weights;
layout(location = 5) in vec4 a_color;
layout(location = 6) in vec2 a_uv1;
layout(location = 7) in vec2 a_uv2;

uniform mat4 u_vp;
uniform mat4 u_model;
uniform int u_is_skinned;
uniform sampler2D u_joint_tex;

// ARKit shape keys built from the hero's own head (deadlockrigs face rules):
// slot k, vertex v at (v % width, k * rows + v / width). When a primitive has
// them they replace the procedural face deform below.
uniform sampler2D u_morph_tex;
uniform int u_morph_count;
uniform int u_morph_width;
uniform int u_morph_rows;
uniform float u_morph_w[64];

vec3 morph_disp() {
    vec3 d = vec3(0.0);
    int v = gl_VertexID;
    for (int k = 0; k < 64; ++k) {
        if (k >= u_morph_count) break;
        float w = u_morph_w[k];
        if (abs(w) < 1e-4) continue;
        d += w * texelFetch(u_morph_tex, ivec2(v % u_morph_width, k * u_morph_rows + v / u_morph_width), 0).xyz;
    }
    return d;
}

// Real-time anatomical GPU facial solver (auto-calibrated per hero: Haze, Necro, Chessmaster, etc.).
// Supports per-primitive roles (0=None/Rigid, 1=Skin, 2=Eyeball rigid sphere, 3=Brows/Lashes),
// TMJ jaw hinge rotation, spherical eyelid wrap, nose protection, and finite-difference normals.
uniform int u_face_active;
uniform int u_face_role;
uniform int u_head_joint;
uniform int u_has_eyeball_mesh;
uniform vec4 u_face_origin;    // xyz = head bind origin, w = face_scale
uniform vec4 u_face_eye;       // x = eye_x, y = eye_y, z = eye_z, w = eye_radius
uniform vec4 u_face_mouth;     // x = mouth_half_w, y = mouth_y, z = mouth_z, w = chin_y
uniform vec4 u_face_brow_nose; // x = brow_y, y = nose_y, z = nose_z, w = front_z
uniform vec4 u_face_a;         // smile_l, smile_r, mouth_open, mouth_pucker
uniform vec4 u_face_b;         // brow_l, brow_r, brow_angry, brow_sad
uniform vec4 u_face_c;         // blink_l, blink_r, eye_wide, squint
uniform vec4 u_face_d;         // cheek_puff, sneer, gaze_x, gaze_y
uniform vec4 u_face_e;         // jaw_shift, mouth_shift, upper_lip_up, lower_lip_dn

out vec3 v_world_pos;
out vec3 v_normal;
out vec2 v_uv;
out vec4 v_color;
out vec2 v_uv1;
out vec2 v_uv2;

mat4 get_joint(int idx) {
    return mat4(
        texelFetch(u_joint_tex, ivec2(0, idx), 0),
        texelFetch(u_joint_tex, ivec2(1, idx), 0),
        texelFetch(u_joint_tex, ivec2(2, idx), 0),
        texelFetch(u_joint_tex, ivec2(3, idx), 0)
    );
}

float g2(vec2 p, vec2 c, vec2 r) {
    vec2 d = (p - c) / max(r, vec2(0.002));
    return exp(-dot(d, d));
}

vec3 rot_eyeball_vec(vec3 v, float gaze_x, float gaze_y) {
    float yaw = gaze_x * 0.42;    // ~24 deg left/right
    float pitch = -gaze_y * 0.34; // ~19 deg up/down
    float cp = cos(pitch), sp = sin(pitch);
    vec3 p1 = vec3(v.x, v.y * cp - v.z * sp, v.y * sp + v.z * cp);
    float cy = cos(yaw), sy = sin(yaw);
    return vec3(p1.x * cy + p1.z * sy, p1.y, -p1.x * sy + p1.z * cy);
}

// Shared brow + eyelid displacement evaluated identically on Skin (role 1) and BrowsLashes (role 3)
// so separate brow/eyelash strips (e.g. Necro) stay locked onto the underlying face skin.
vec3 eval_brow_eyelid_disp(vec3 rel, float sc, float side_blend) {
    float eye_x = u_face_eye.x;
    float eye_y = u_face_eye.y;
    float eye_r = u_face_eye.w;
    float brow_y = u_face_brow_nose.x;
    float nose_y = u_face_brow_nose.y;

    float sx = rel.x >= 0.0 ? 1.0 : -1.0;
    vec2 xy = rel.xy;

    float smile_l = u_face_a.x;
    float smile_r = u_face_a.y;
    float side_smile = mix(smile_r, smile_l, side_blend);
    float duchenne = max(side_smile, 0.0);

    float brow_l = u_face_b.x;
    float brow_r = u_face_b.y;
    float side_brow = mix(brow_r, brow_l, side_blend);
    float brow_angry = u_face_b.z;
    float brow_sad = u_face_b.w;

    float blink_l = u_face_c.x;
    float blink_r = u_face_c.y;
    float side_blink = mix(blink_r, blink_l, side_blend);
    float eye_wide = u_face_c.z;
    float squint = u_face_c.w;

    // Keep nose bridge crisp and unaffected by adjacent brow/lid muscles
    float nose_prot = 1.0 - 0.80 * g2(xy, vec2(0.0, nose_y + 0.010 * sc), vec2(0.016 * sc, 0.022 * sc));

    vec3 d = vec3(0.0);

    // 1. Eyebrows (inner glabella, mid arch, outer tail)
    float eff_brow = side_brow + eye_wide * 0.14;
    if (abs(eff_brow) > 0.001 || brow_angry > 0.001 || brow_sad > 0.001) {
        float w_brow = g2(xy, vec2(sx * eye_x, brow_y), vec2(0.032 * sc, 0.018 * sc));
        d.y += eff_brow * 0.0125 * sc * w_brow;
        d.z += max(eff_brow, 0.0) * 0.0032 * sc * w_brow;

        float w_inner = g2(xy, vec2(sx * (eye_x * 0.48), brow_y - 0.003 * sc), vec2(0.022 * sc, 0.017 * sc));
        float w_outer = g2(xy, vec2(sx * (eye_x * 1.38), brow_y), vec2(0.023 * sc, 0.017 * sc));
        d.y += (-brow_angry * 0.0135 + brow_sad * 0.0120) * sc * w_inner;
        d.x -= sx * brow_angry * 0.0055 * sc * w_inner;
        d.z += brow_angry * 0.0045 * sc * w_inner;
        d.y += (brow_angry * 0.0045 - brow_sad * 0.0085) * sc * w_outer;
    }

    // 2. Spherical Eyelids (Blink L/R, Eye Wide, Squint + subtle Duchenne smile synergy)
    float eff_squint = clamp(squint + duchenne * 0.18, 0.0, 1.25);
    float hood = brow_angry * 0.14;
    if (side_blink > 0.001 || eye_wide > 0.001 || eff_squint > 0.001 || hood > 0.001) {
        float upper_split = smoothstep(eye_y - 0.003 * sc, eye_y + 0.005 * sc, rel.y);
        float lower_split = smoothstep(eye_y + 0.003 * sc, eye_y - 0.005 * sc, rel.y);
        float eye_span_x = max(eye_r * 1.18, 0.022 * sc);
        float lid_span_y = max(eye_r * 0.68, 0.013 * sc);

        float w_ulid = g2(xy, vec2(sx * eye_x, eye_y + eye_r * 0.46), vec2(eye_span_x, lid_span_y)) * upper_split;
        float w_llid = g2(xy, vec2(sx * eye_x, eye_y - eye_r * 0.46), vec2(eye_span_x, lid_span_y)) * lower_split;

        // Upper lid glides DOWN and slightly FORWARD over eyeball sphere curvature (no flat collapse!)
        float ulid_drop = side_blink * (eye_r * 0.72) + hood * (eye_r * 0.22) - eye_wide * (eye_r * 0.36);
        d.y -= ulid_drop * w_ulid;
        d.z += side_blink * (eye_r * 0.24) * w_ulid;

        // Lower lid rises subtly on blink/squint and opens softly on eye_wide
        float llid_lift = side_blink * (eye_r * 0.18) + eff_squint * (eye_r * 0.38) - eye_wide * (eye_r * 0.16);
        d.y += llid_lift * w_llid;
        d.z += (side_blink * 0.002 + eff_squint * 0.003) * sc * w_llid;
    }

    return d * nose_prot;
}

vec3 compute_face_deform(vec3 pos, int role) {
    if (u_face_active == 0 || u_is_skinned == 0 || u_head_joint < 0 || role == 0) {
        return vec3(0.0);
    }

    float sc = max(u_face_origin.w, 0.55);
    vec3 rel = pos - u_face_origin.xyz;

    // Role 2: Separate Eyeball mesh (e.g. Chessmaster's `chessmaster_eyes` without eye bones).
    // Performs exact 3D RIGID spherical rotation around each eyeball's measured center!
    if (role == 2) {
        float gaze_x = u_face_d.z;
        float gaze_y = u_face_d.w;
        if (abs(gaze_x) < 0.001 && abs(gaze_y) < 0.001) {
            return vec3(0.0);
        }
        float sx = rel.x >= 0.0 ? 1.0 : -1.0;
        vec3 eye_c = vec3(sx * u_face_eye.x, u_face_eye.y, u_face_eye.z);
        vec3 v = rel - eye_c;
        return rot_eyeball_vec(v, gaze_x, gaze_y) - v;
    }

    float head_w = 0.0;
    if (int(a_joints.x + 0.5) == u_head_joint) head_w += a_weights.x;
    if (int(a_joints.y + 0.5) == u_head_joint) head_w += a_weights.y;
    if (int(a_joints.z + 0.5) == u_head_joint) head_w += a_weights.z;
    if (int(a_joints.w + 0.5) == u_head_joint) head_w += a_weights.w;
    if (head_w < 0.25) {
        return vec3(0.0);
    }

    float eye_x = u_face_eye.x;
    float eye_y = u_face_eye.y;
    float eye_r = u_face_eye.w;
    float mouth_hw = u_face_mouth.x;
    float mouth_y = u_face_mouth.y;
    float mouth_z = u_face_mouth.z;
    float chin_y = u_face_mouth.w;
    float brow_y = u_face_brow_nose.x;
    float nose_y = u_face_brow_nose.y;
    float front_z = u_face_brow_nose.w;

    // Jaw hinge, computed OUTSIDE the front-of-face mask so the whole lower jaw
    // follows: lips and chin, but also lower teeth, tongue and the inner mouth
    // cavity modeled behind the lips (they sit deeper than the face skin).
    vec3 jaw_disp = vec3(0.0);
    {
        float mo = u_face_a.z;
        float js = u_face_e.x;
        if ((mo > 0.001 || abs(js) > 0.001) && role != 3) {
            vec3 jaw_piv = vec3(0.0, eye_y - 0.028 * sc, mouth_z - 0.085 * sc);
            float below_lip = smoothstep(mouth_y + 0.003 * sc, mouth_y - 0.012 * sc, rel.y);
            float jaw_x = smoothstep(0.095 * sc, 0.048 * sc, abs(rel.x));
            // Depth: from well inside the mouth cavity (behind the lips) to the front.
            float in_front = smoothstep(mouth_z - 0.160 * sc, mouth_z - 0.110 * sc, rel.z);
            float above_neck = smoothstep(chin_y - 0.045 * sc, chin_y - 0.008 * sc, rel.y);
            float w_jaw = below_lip * jaw_x * in_front * above_neck * smoothstep(0.30, 0.78, head_w);
            if (w_jaw > 0.0005) {
                vec3 v = rel - jaw_piv;
                if (mo > 0.001) {
                    float ang = mo * 0.36; // ~20.6 deg natural jaw opening arc
                    float ca = cos(ang), sa = sin(ang);
                    vec3 v_rot = vec3(v.x, v.y * ca - v.z * sa, v.y * sa + v.z * ca);
                    jaw_disp += (v_rot - v) * w_jaw;
                }
                jaw_disp.x += js * 0.011 * sc * w_jaw;
            }
        }
    }
    // Teeth / tongue / gums: rigid jaw motion only (never the skin sculpting).
    if (role == 4) {
        return jaw_disp;
    }

    float face_mask = smoothstep(0.30, 0.78, head_w)
        * smoothstep(front_z * 0.45, front_z, rel.z)
        * smoothstep(brow_y + 0.068 * sc, brow_y + 0.022 * sc, rel.y)
        * smoothstep(chin_y - 0.032 * sc, chin_y + 0.006 * sc, rel.y)
        * smoothstep(0.118 * sc, 0.078 * sc, abs(rel.x));
    if (face_mask < 0.001) {
        return role == 1 ? jaw_disp : vec3(0.0);
    }

    // Smooth blend across X=0 so asymmetric L/R poses never create a vertical crease down the nose/lip center.
    float side_blend = smoothstep(-0.010 * sc, 0.010 * sc, rel.x);

    // Role 3: Separate eyebrow & eyelash strips (e.g. Necro `necro.head[1]`).
    if (role == 3) {
        return eval_brow_eyelid_disp(rel, sc, side_blend) * face_mask;
    }

    // Role 1: Full anatomical facial skin deformation.
    vec2 xy = rel.xy;
    float sx = rel.x >= 0.0 ? 1.0 : -1.0;

    float smile_l = u_face_a.x;
    float smile_r = u_face_a.y;
    float side_smile = mix(smile_r, smile_l, side_blend);
    float duchenne = max(side_smile, 0.0);
    float mouth_open = u_face_a.z;
    float pucker = u_face_a.w;

    float cheek_puff = u_face_d.x;
    float sneer = u_face_d.y;
    float gaze_x = u_face_d.z;
    float gaze_y = u_face_d.w;

    float jaw_shift = u_face_e.x;
    float mouth_shift = u_face_e.y;
    float upper_lip_up = u_face_e.z;
    float lower_lip_dn = u_face_e.w;

    // Nose-bridge protection keeps the nose solid and sculpted during smiles, yawns, and brow moves.
    float nose_prot = 1.0 - 0.84 * g2(xy, vec2(0.0, nose_y), vec2(0.017 * sc, 0.020 * sc));

    vec3 d = eval_brow_eyelid_disp(rel, sc, side_blend);

    // 1. Anatomical TMJ Jaw Hinge (rotates lower jaw cleanly around pivot behind the ear/cheek)
    if (mouth_open > 0.001) {
        {
            // (The jaw rotation itself is `jaw_disp`, applied outside the face mask.)
            // Subtle cheek thinning for volume conservation + tiny upper-lip clearance
            d.x -= sx * mouth_open * 0.0035 * sc * g2(xy, vec2(sx * (mouth_hw + 0.015 * sc), mouth_y + 0.010 * sc), vec2(0.025 * sc, 0.026 * sc));
            float w_ulip = g2(xy, vec2(0.0, mouth_y + 0.010 * sc), vec2(mouth_hw * 0.85, 0.011 * sc))
                * smoothstep(mouth_y - 0.002 * sc, mouth_y + 0.005 * sc, rel.y) * nose_prot;
            d.y += mouth_open * 0.0035 * sc * w_ulip;
        }
    }

    // 2. Curved Smile / Frown & Zygomatic Cheek Lift (independent L/R!)
    if (abs(side_smile) > 0.001) {
        float w_corner = g2(xy, vec2(sx * mouth_hw, mouth_y), vec2(0.024 * sc, 0.020 * sc)) * nose_prot;
        // Corners wrap smoothly BACK along the curved dental arch instead of floating forward
        d.y += side_smile * 0.0125 * sc * w_corner;
        d.x += sx * side_smile * 0.0065 * sc * w_corner;
        d.z -= side_smile * 0.0072 * sc * w_corner;

        // Natural zygomatic / cheek apple lift on positive smile
        float w_cheek = g2(xy, vec2(sx * (mouth_hw + 0.016 * sc), mouth_y + 0.030 * sc), vec2(0.030 * sc, 0.025 * sc)) * nose_prot;
        d.y += duchenne * 0.0070 * sc * w_cheek;
        d.z += duchenne * 0.0048 * sc * w_cheek;
    }

    // 3. Mouth Pucker / Wide Stretch & Horizontal Shift
    if (abs(pucker) > 0.001 || abs(mouth_shift) > 0.001) {
        float w_lips = g2(xy, vec2(0.0, mouth_y), vec2(mouth_hw * 1.25, 0.022 * sc)) * nose_prot;
        d.x -= rel.x * pucker * 0.24 * w_lips;
        d.z += pucker * 0.0115 * sc * w_lips;
        d.x += mouth_shift * 0.0095 * sc * w_lips;
    }

    // 4. Independent Upper Lip Raise / Lower Lip Drop (lip curl & speech visemes)
    if (abs(upper_lip_up) > 0.001) {
        float w_ul = g2(xy, vec2(0.0, mouth_y + 0.009 * sc), vec2(mouth_hw * 0.88, 0.012 * sc))
            * smoothstep(mouth_y - 0.002 * sc, mouth_y + 0.004 * sc, rel.y) * nose_prot;
        d.y += upper_lip_up * 0.0085 * sc * w_ul;
        d.z += max(upper_lip_up, 0.0) * 0.0035 * sc * w_ul;
    }
    if (abs(lower_lip_dn) > 0.001) {
        float w_ll = g2(xy, vec2(0.0, mouth_y - 0.009 * sc), vec2(mouth_hw * 0.88, 0.013 * sc))
            * smoothstep(mouth_y + 0.002 * sc, mouth_y - 0.004 * sc, rel.y);
        d.y -= lower_lip_dn * 0.0095 * sc * w_ll;
        d.z += max(lower_lip_dn, 0.0) * 0.0040 * sc * w_ll;
    }

    // 5. Cheek Puff & Sneer (nostril / upper-lip snarl)
    if (abs(cheek_puff) > 0.001) {
        float w_ch = g2(xy, vec2(sx * (mouth_hw + 0.019 * sc), mouth_y + 0.024 * sc), vec2(0.030 * sc, 0.028 * sc)) * nose_prot;
        d.x += sx * cheek_puff * 0.0115 * sc * w_ch;
        d.z += cheek_puff * 0.0095 * sc * w_ch;
    }
    if (sneer > 0.001) {
        float sn_y = mix(mouth_y, nose_y, 0.52);
        float w_sn = g2(xy, vec2(sx * 0.019 * sc, sn_y), vec2(0.020 * sc, 0.016 * sc));
        d.y += sneer * 0.0095 * sc * w_sn;
        d.x += sx * sneer * 0.0022 * sc * w_sn;
        d.z += sneer * 0.0042 * sc * w_sn;
    }

    // 6. Fallback painted-eye gaze shift ONLY on heroes with no eye bones & no separate eyeball mesh (e.g. Haze)
    // (When an Eyeball mesh exists, Role 2 rotates the actual 3D eyeballs cleanly!)
    if ((abs(gaze_x) > 0.001 || abs(gaze_y) > 0.001) && u_has_eyeball_mesh == 0) {
        float w_eye = g2(xy, vec2(sx * eye_x, eye_y), vec2(eye_r * 0.88, eye_r * 0.65));
        d.x += gaze_x * 0.0070 * sc * w_eye;
        d.y += gaze_y * 0.0052 * sc * w_eye;
    }

    return d * face_mask + jaw_disp;
}

void main() {
    bool use_morph = u_morph_count > 0;
    int role = use_morph ? 0 : u_face_role;
    vec3 base_disp = use_morph ? morph_disp() : compute_face_deform(a_pos, role);
    vec3 local_pos = a_pos + base_disp;
    vec3 local_nrm = a_normal;

    if (u_face_active != 0 && u_is_skinned != 0 && u_head_joint >= 0) {
        if (role == 2 && (abs(u_face_d.z) > 0.001 || abs(u_face_d.w) > 0.001)) {
            local_nrm = rot_eyeball_vec(a_normal, u_face_d.z, u_face_d.w);
        } else if (role == 1 && dot(base_disp, base_disp) > 1e-10) {
            // Finite-difference tangent normal recomputation for sculpted, natural facial lighting!
            vec3 n0 = normalize(a_normal);
            vec3 up = abs(n0.y) < 0.9 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0);
            vec3 t1 = normalize(cross(up, n0));
            vec3 t2 = normalize(cross(n0, t1));
            float eps = 0.003;
            vec3 p1 = (a_pos + t1 * eps) + compute_face_deform(a_pos + t1 * eps, role);
            vec3 p2 = (a_pos + t2 * eps) + compute_face_deform(a_pos + t2 * eps, role);
            vec3 dn = cross(p1 - local_pos, p2 - local_pos);
            if (dot(dn, dn) > 1e-12) {
                vec3 nn = normalize(dn);
                if (dot(nn, n0) < 0.0) nn = -nn;
                local_nrm = normalize(mix(n0, nn, 0.85));
            }
        }
    }

    mat4 skin_mat = u_model;
    if (u_is_skinned == 1) {
        float wsum = a_weights.x + a_weights.y + a_weights.z + a_weights.w;
        vec4 w = wsum > 0.0001 ? a_weights / wsum : vec4(1.0, 0.0, 0.0, 0.0);
        skin_mat =
            w.x * get_joint(int(a_joints.x)) +
            w.y * get_joint(int(a_joints.y)) +
            w.z * get_joint(int(a_joints.z)) +
            w.w * get_joint(int(a_joints.w));
    }
    vec4 world_pos = skin_mat * vec4(local_pos, 1.0);
    v_world_pos = world_pos.xyz;
    v_normal = normalize(mat3(skin_mat) * local_nrm);
    v_uv = a_uv;
    v_color = a_color;
    v_uv1 = (u_is_skinned == 1) ? vec2(-1.0) : a_uv1;
    v_uv2 = (u_is_skinned == 1) ? vec2(0.0) : a_uv2;
    gl_Position = u_vp * world_pos;
}
"#;

pub(super) const MESH_FS: &str = r#"#version 330 core
in vec3 v_world_pos;
in vec3 v_normal;
in vec2 v_uv;
in vec4 v_color;
in vec2 v_uv1;
in vec2 v_uv2;

uniform sampler2D u_albedo;
uniform sampler2D u_orm_tex;             // R = Baked AO, G = Roughness, B = Metallic
uniform sampler2D u_emissive_tex;        // Emissive glow (eyes, magic jars, accents)
uniform int u_face_role;                 // see FacePrimRole (shared with the vertex stage)
uniform sampler2D u_normal_tex;          // Tangent-space normal map
uniform sampler2D u_shadow_map;          // Directional skylight shadow map
uniform sampler2D u_lm_irradiance;       // Baked indirect irradiance map (directional_irradiance_sh2_dc)
uniform sampler2D u_lm_shadows;          // Baked primary direct sun/sky shadow mask (R channel)
uniform sampler2D u_world_overlay_tex;   // World-space stone/brick/plaster architectural overlay
uniform sampler2D u_emissive_overlay_tex;// Layer 2 lit window / emissive facade mask
uniform int u_has_lightmaps;
uniform vec4 u_base_color;
uniform vec4 u_mat_pbr;                  // x = roughness_factor, y = metallic_factor, z = alpha_mode, w = alpha_cutoff
uniform vec4 u_env_flags;                // x = is_flat_stub (1x1), y = is_baked_world, z = is_npr, w = is_glass
uniform vec4 u_layer_cb;                 // layer 1 roughness (x * c + o), metalness (z * c + w)
uniform vec4 u_mat_extra;                // x = overlay_tiling_m, y = has_overlay, z = vertex_color_strength, w = has_emissive_overlay
uniform vec3 u_emissive_overlay_tint;
uniform vec3 u_fog_color;
uniform vec4 u_fog_params;               // x = start_m, y = end_m, z = max_density, w = active
uniform vec4 u_emissive_factor; // rgb tint, w = self-illum albedo factor
uniform vec3 u_cam_pos;
uniform int u_mode;
uniform mat4 u_shadow_vp;
uniform int u_shadow_active;
// Key local light shadow (perspective map from one point light, e.g. a lamp in the
// hideout lobby). u_key_shadow_light = light index + 1 (0 = none).
uniform sampler2D u_key_shadow_map;
uniform mat4 u_key_shadow_vp;
uniform int u_key_shadow_light;

uniform int u_use_custom_lights;
uniform float u_ambient;
uniform int u_light_count;
uniform vec4 u_light_pos_dir[64];
uniform vec4 u_light_col_int[64];
// Spot cones: xyz = direction the light points to, w = cos(outer); w < -1.5 = omni.
uniform vec4 u_light_spot[64];
uniform float u_light_spot_inner[64];

// Soft spot-cone falloff for light `i`; `ldir` points from the surface to the light.
float spot_cone(int i, vec3 ldir) {
    vec4 s = u_light_spot[i];
    if (s.w < -1.5) return 1.0;
    float cd = dot(-ldir, normalize(s.xyz));
    return smoothstep(s.w, max(u_light_spot_inner[i], s.w + 0.001), cd);
}

// Valve / Deadlock stylized NPR global parameters (u_mode == 4)
uniform vec4 u_dl_shadow_tint;    // rgb = cool shadow tint, a = ramp_softness
uniform vec4 u_dl_params;         // x = rim_intensity, y = spec_cutoff, z = outline_strength, w = bloom
uniform vec4 u_dl_params2;        // x = light_wrap, y = diffuse_pbr_blend, z = spec_steps, w = spec_reflectance
uniform vec4 u_dl_params3;        // x = spec_tint, y = ambient_level, z = ao_strength, w = exposure EV
uniform int u_dl_filmic;          // 1 = Deadlock filmic tonemapper (basepostprocess_deadlock.vpost), 0 = AgX
uniform int u_dl_use_mat;         // 1 = use per-material .vmat NPR values below when present
// Per-material NPR values from <model>.npr_materials.json (see npr_material.rs).
uniform vec4 u_npr0;              // rgb = transmissive colour (sRGB), w = 1 when known
uniform vec4 u_npr1;              // xyz = albedo contrast / saturation / brightness, w = rim mask
uniform vec4 u_npr2;              // rgb = solid outline tint (sRGB), w = outline mask (-1 = no outline)
// Stylized ink-drawing look (u_mode == 5): x = cel bands, y = paper wash
uniform vec4 u_st_params;

out vec4 frag_color;

vec3 agx_tonemap(vec3 x) {
    // Troy Sobotka AgX analytical curve — smooth highlight desaturation (Source 2 / Deadlock look)
    const mat3 agx_mat = mat3(
        0.842479062253094, 0.0423282422610123, 0.0423756549057051,
        0.0784335999999992, 0.878468636469772, 0.0784336,
        0.0792237451477643, 0.0791661274605434, 0.879142973793104
    );
    const mat3 agx_mat_inv = mat3(
        1.19687900512017, -0.0528968517574562, -0.0529716355144438,
        -0.0980208811401368, 1.15190312990417, -0.0980434501171241,
        -0.0990297440797205, -0.0989611768448433, 1.15107367264116
    );
    vec3 val = agx_mat * max(x, vec3(1e-6));
    val = clamp((log2(val) + 12.47393) / 16.5, 0.0, 1.0);
    vec3 x2 = val * val;
    vec3 x4 = x2 * x2;
    val = 15.5 * x4 * x2
        - 40.14 * x4 * val
        + 31.96 * x4
        - 6.868 * x2 * val
        + 0.4298 * x2
        + 0.1191 * val
        - 0.00232;
    return clamp(agx_mat_inv * val, 0.0, 1.0);
}

// Deadlock filmic curve: CToneMappingLayer of postprocessing/basepostprocess_deadlock.vpost
// (shoulder 0.3538, linear 0.3258, angle 0.2528, toe 0.6966 / 0.0 / 0.7819, white 3.9996,
// exposure bias 0.8992). Returns linear; caller encodes to display gamma.
vec3 dl_filmic_curve(vec3 x) {
    const float A = 0.3538;
    const float B = 0.3258;
    const float C = 0.2528;
    const float D = 0.6966;
    const float E = 0.0;
    const float F = 0.7819;
    return ((x * (A * x + C * B) + D * E) / (x * (A * x + B) + D * F)) - E / F;
}

vec3 dl_tonemap(vec3 lit) {
    float ev = exp2(u_dl_params3.w);
    if (u_dl_filmic == 1) {
        // 3.0 = viewport auto-exposure stand-in, calibrated so lightmapped mid-grey
        // lands where the AgX path put it.
        vec3 x = max(lit, vec3(0.0)) * (3.0 * 0.8992 * ev);
        const float W = 3.9996;
        vec3 white = dl_filmic_curve(vec3(W));
        vec3 lin = clamp(dl_filmic_curve(x) / white, 0.0, 1.0);
        return pow(lin, vec3(1.0 / 2.2));
    }
    return agx_tonemap(lit * ev);
}

// Symmetric S-curve "step" used by Deadlock NPR for diffuse and specular bands:
// x in [0,1], sharp_exp >= 1 (1 = linear, larger = harder edge at 0.5).
float dl_step_curve(float x, float sharp_exp) {
    bool upper = x > 0.5;
    float m = upper ? 1.0 - x : x;
    float y = pow(0.5, 1.0 - sharp_exp) * pow(max(m, 0.0), sharp_exp);
    return upper ? 1.0 - y : y;
}

// Staircase of `steps` bands, each smoothed by dl_step_curve.
float dl_stair(float x, float sharp_exp) {
    float f = fract(x);
    return (x - f) + dl_step_curve(f, sharp_exp);
}

// Stepped, wrapped NPR direct diffuse for one light (g_bNPRDirectDiffuse).
float dl_npr_diffuse(float ndl, float wrap, float sharp, float pbr_blend) {
    float t = clamp(2.0 * ndl + 2.0 * wrap - 1.5, 0.0, 1.0);
    float stepped = dl_step_curve(t, 1.0 / (1.0 - sharp));
    return mix(stepped, ndl, pbr_blend);
}

// Quantized GGX specular (g_bNPRDirectSpecular). Returns the scalar band energy.
float dl_npr_specular(vec3 n, vec3 l, vec3 v, float ndl, float rough, float steps, float sharp) {
    float r = max(rough * (1.0 - 0.2), 0.03); // g_fNPRSpecularRoughnessBias
    float a = r * r;
    float a2 = a * a;
    vec3 h = normalize(l + v);
    float ndh = dot(h, n);
    float ndv = clamp(dot(n, v), 0.0, 1.0);
    float dd = (ndh * a2 - ndh) * ndh + 1.0;
    float D = a2 / max(1e-8, dd * dd);
    float vis = 0.5 / max(1e-5, ndl * (ndv * (1.0 - a) + a) + ndv * (ndl * (1.0 - a) + a));
    float spec = D * vis * ndl;
    float x = clamp(spec, 0.0, 1.0) * steps;
    float sharp_exp = 1.0 / (0.01 - rough * (sharp - 0.99));
    float band = dl_stair(x, sharp_exp) / steps;
    return band * (0.5 / (1.0 - exp2(-3.32193 * r * r)));
}

// Multi-bounce AO (Jimenez GTAO fit), as pbr.vfx applies it to the bounce term.
vec3 dl_multibounce_ao(float vis, vec3 albedo) {
    vec3 a = 2.0404 * albedo - 0.3324;
    vec3 b = -4.7951 * albedo + 0.6417;
    vec3 c = 2.7552 * albedo + 0.6903;
    return max(vec3(vis), ((vis * a + b) * vis + c) * vis);
}

// Ambient cube lookup with squared-component weights (Source 2 style), Y-up.
// Source 2 self-illum colour: tint, blended toward the albedo by
// g_flSelfIllumAlbedoFactor1 (Deadlock eyes glow in their iris colour).
vec3 emissive_tint(vec3 lin_albedo) {
    return u_emissive_factor.rgb * mix(vec3(1.0), lin_albedo, clamp(u_emissive_factor.w, 0.0, 1.0));
}

vec3 dl_amb_cube(vec3 d, vec3 ground, vec3 horizon, vec3 sky) {
    float y2 = d.y * d.y;
    return horizon * (1.0 - y2) + (d.y > 0.0 ? sky : ground) * y2;
}

vec3 perturb_normal(vec3 n, vec3 pos, vec2 uv) {
    vec3 map_n = texture(u_normal_tex, uv).xyz * 2.0 - 1.0;
    if (abs(map_n.x) + abs(map_n.y) < 0.015) return n;
    vec3 dp1 = dFdx(pos);
    vec3 dp2 = dFdy(pos);
    vec2 duv1 = dFdx(uv);
    vec2 duv2 = dFdy(uv);
    vec3 dp2perp = cross(dp2, n);
    vec3 dp1perp = cross(n, dp1);
    vec3 t = dp2perp * duv1.x + dp1perp * duv2.x;
    vec3 b = dp2perp * duv1.y + dp1perp * duv2.y;
    float max_tb = max(dot(t, t), dot(b, b));
    if (max_tb < 1e-10) return n;
    float invmax = inversesqrt(max_tb);
    return normalize(t * (map_n.x * invmax) + b * (map_n.y * invmax) + n * map_n.z);
}

float hash31(vec3 p) {
    p = fract(p * 0.3183099 + vec3(0.11, 0.17, 0.23));
    p *= 17.0;
    return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}

float vnoise3(vec3 x) {
    vec3 i = floor(x);
    vec3 f = fract(x);
    f = f * f * (3.0 - 2.0 * f);
    float n000 = hash31(i + vec3(0.0, 0.0, 0.0));
    float n100 = hash31(i + vec3(1.0, 0.0, 0.0));
    float n010 = hash31(i + vec3(0.0, 1.0, 0.0));
    float n110 = hash31(i + vec3(1.0, 1.0, 0.0));
    float n001 = hash31(i + vec3(0.0, 0.0, 1.0));
    float n101 = hash31(i + vec3(1.0, 0.0, 1.0));
    float n011 = hash31(i + vec3(0.0, 1.0, 1.0));
    float n111 = hash31(i + vec3(1.0, 1.0, 1.0));
    return mix(
        mix(mix(n000, n100, f.x), mix(n010, n110, f.x), f.y),
        mix(mix(n001, n101, f.x), mix(n011, n111, f.x), f.y),
        f.z
    );
}

// World-space architectural micro-detail for 1x1 stub materials missing Source 2 WorldOverlay/Layer2.
float world_overlay_detail(vec3 pos) {
    float macro = vnoise3(pos * 0.55);
    float fine = vnoise3(pos * 4.2);
    float micro = vnoise3(pos * 13.5);
    return mix(0.84, 1.14, macro * 0.50 + fine * 0.32 + micro * 0.18);
}

float sample_key_shadow(vec3 pos, vec3 n, vec3 ldir) {
    vec4 lp = u_key_shadow_vp * vec4(pos, 1.0);
    if (lp.w <= 0.0001) return 1.0;
    vec3 proj = (lp.xyz / lp.w) * 0.5 + 0.5;
    if (proj.z > 1.0 || proj.x < 0.0 || proj.x > 1.0 || proj.y < 0.0 || proj.y > 1.0) {
        return 1.0;
    }
    float bias = max(0.0012 * (1.0 - max(dot(n, ldir), 0.0)), 0.00025);
    float vis = 0.0;
    vec2 texel = vec2(1.0 / 1536.0);
    for (int ox = -1; ox <= 1; ++ox) {
        for (int oy = -1; oy <= 1; ++oy) {
            float d = texture(u_key_shadow_map, proj.xy + vec2(ox, oy) * texel * 1.5).r;
            vis += (proj.z - bias <= d) ? 1.0 : 0.0;
        }
    }
    return mix(0.18, 1.0, vis / 9.0);
}

float sample_shadow(vec3 pos, vec3 n, vec3 ldir) {
    if (u_shadow_active == 0) return 1.0;
    vec4 lp = u_shadow_vp * vec4(pos, 1.0);
    vec3 proj = (lp.xyz / max(lp.w, 0.0001)) * 0.5 + 0.5;
    if (proj.z > 1.0 || proj.x < 0.0 || proj.x > 1.0 || proj.y < 0.0 || proj.y > 1.0) {
        return 1.0;
    }
    float bias = max(0.0032 * (1.0 - max(dot(n, ldir), 0.0)), 0.0008);
    float vis = 0.0;
    vec2 texel = vec2(1.0 / 1536.0);
    for (int ox = -1; ox <= 1; ++ox) {
        for (int oy = -1; oy <= 1; ++oy) {
            float d = texture(u_shadow_map, proj.xy + vec2(ox, oy) * texel).r;
            vis += (proj.z - bias <= d) ? 1.0 : 0.0;
        }
    }
    return mix(0.24, 1.0, vis / 9.0);
}

void shade_main() {
    vec4 albedo_tex = texture(u_albedo, v_uv);
    float tex_alpha = albedo_tex.a * u_base_color.a;
    // Alpha mask discard (e.g. Haze headsmoke, hair cards) & alpha blend (glasses, lace, jars)
    if (u_mat_pbr.z > 0.5 && u_mat_pbr.z < 1.5 && tex_alpha < u_mat_pbr.w) {
        discard;
    }
    float out_alpha = (u_mat_pbr.z > 1.5) ? tex_alpha : 1.0;
    // Decode sRGB COLOR_0 & albedo texture cleanly to linear space (respecting g_fVertexColorStrength1).
    vec3 v_col_lin = pow(max(v_color.rgb, vec3(0.0)), vec3(2.2));
    vec3 lin_tex = pow(max(albedo_tex.rgb, vec3(0.0)), vec3(2.2));
    float vcol_k = clamp(u_mat_extra.z, 0.0, 1.0);
    if (u_afx0.w > 0.5) {
        // Source 2 albedo correction around the texture's mean (its smallest mip), then the masked tint.
        vec3 mean = pow(max(textureLod(u_albedo, v_uv, 16.0).rgb, vec3(0.0)), vec3(2.2));
        float m = afx_mask(albedo_tex.a);
        lin_tex = afx_apply(lin_tex, mean, m);
        if (u_afx2.w > 1.5) vcol_k *= m;
    }
    vec3 v_col_eff = mix(vec3(1.0), v_col_lin, vcol_k);
    vec3 lin_factor = max(u_base_color.rgb * v_col_eff, vec3(0.0));
    vec3 lin_albedo = lin_tex * lin_factor;
    bool has_npr_mat = (u_dl_use_mat == 1) && (u_npr0.w > 0.5);
    if (has_npr_mat) {
        // g_vAlbedoContrastSaturationBrightness1 (g_mAlbedoColorCorrect), in linear space.
        float l = dot(lin_albedo, vec3(0.2125, 0.7154, 0.0721));
        lin_albedo = max(mix(vec3(l), lin_albedo, u_npr1.y), vec3(0.0));
        lin_albedo = max((lin_albedo - 0.214) * u_npr1.x + 0.214, vec3(0.0));
        lin_albedo *= u_npr1.z;
    }
    // alpha_mode 3: additive unlit card (Source 2 F_ADDITIVE_BLEND + F_UNLIT), w = brightness scale.
    if (u_mat_pbr.z > 2.5) {
        vec3 glow_self = pow(max(texture(u_emissive_tex, v_uv).rgb, vec3(0.0)), vec3(2.2)) * emissive_tint(lin_albedo);
        vec3 glow_col = (lin_albedo + glow_self) * u_mat_pbr.w * albedo_tex.a;
        if (u_game_lighting == 1) {
            // Game-lit: base colour x alpha as deadlockrigs draws F_UNLIT additive cards (the
            // export already carries g_flUnlitAdditiveScale1's look; scaling again made the
            // Hideout's tower glow 4x too bright).
            glow_col = lin_albedo * albedo_tex.a;
            // The card adds linear light that the fog fades (fog(x) - fog(0) keeps only
            // the surviving part, the fogs being linear in x), then exposure + filmic curve.
            vec3 z = vec3(0.0);
            vec3 g = game_cubemap_fog(game_gradient_fog(glow_col, v_world_pos), v_world_pos)
                   - game_cubemap_fog(game_gradient_fog(z, v_world_pos), v_world_pos);
            g = game_volumetric_fog(g, v_world_pos) - game_volumetric_fog(z, v_world_pos);
            frag_color = vec4(game_tonemap(max(g, vec3(0.0)) * game_vignette()), 1.0);
            return;
        }
        frag_color = vec4(pow(clamp(glow_col, vec3(0.0), vec3(1.0)), vec3(1.0 / 2.2)), 1.0);
        return;
    }

    // Unlit (F_UNLIT, alpha_cutoff = -1, opaque or blended): the albedo as is, only exposed and tonemapped.
    if ((u_mat_pbr.z < 0.5 || (u_mat_pbr.z > 1.5 && u_mat_pbr.z < 2.5)) && u_mat_pbr.w < -0.5 && u_mode == 4) {
        float ua = (u_game_lighting == 1 && u_mat_pbr.z < 0.5) ? game_bloom_alpha(lin_albedo, lin_albedo) : out_alpha;
        frag_color = vec4(u_game_lighting == 1 ? game_finish(lin_albedo, v_world_pos) : dl_tonemap(lin_albedo), ua);
        return;
    }

    vec3 geom_n = normalize(v_normal);
    if (u_mat_extra.y > 0.5 && u_env_flags.y > 0.5) {
        vec3 an = abs(geom_n);
        an = an / max(an.x + an.y + an.z, 0.001);
        float ov_sc = 1.0 / max(u_mat_extra.x, 1.0);
        vec3 ox = texture(u_world_overlay_tex, v_world_pos.zy * ov_sc).rgb;
        vec3 oy = texture(u_world_overlay_tex, v_world_pos.xz * ov_sc).rgb;
        vec3 oz = texture(u_world_overlay_tex, v_world_pos.xy * ov_sc).rgb;
        vec3 ov = pow(max(ox * an.x + oy * an.y + oz * an.z, vec3(0.0)), vec3(2.2));
        lin_albedo *= clamp(ov / 0.50, vec3(0.62), vec3(1.36));
    } else if (u_env_flags.x > 0.5 && u_env_flags.y > 0.5 && u_env_flags.w < 0.5) {
        lin_albedo *= world_overlay_detail(v_world_pos);
    }

    vec3 v = normalize(u_cam_pos - v_world_pos);
    if (u_env_flags.w > 0.5) {
        // Source 2 architectural glass (F_GLASS): see-through arched panes + subtle blue-green Fresnel sheen.
        float fres_g = pow(1.0 - max(dot(geom_n, v), 0.0), 3.0);
        out_alpha = clamp(mix(0.11, 0.42, fres_g), 0.08, 0.50);
        // F_GLASS's g_tGlassMask is ~1 (clear glass) on these panes: the grime colour texture
        // hardly shows in the game, so take its mean instead of drawing its spots.
        lin_albedo = pow(max(textureLod(u_albedo, v_uv, 16.0).rgb, vec3(0.0)), vec3(2.2)) * lin_factor;
        lin_albedo = mix(lin_albedo * 0.35 + vec3(0.025, 0.055, 0.075), vec3(0.18, 0.30, 0.36), fres_g);
    }

    if (u_mode == 0) {
        // Unshaded keeps the eyes' own glow: some (Rem) are a flat grey without it.
        vec3 flat_col = lin_albedo;
        if (u_face_role == 2) {
            flat_col += pow(max(texture(u_emissive_tex, v_uv).rgb, vec3(0.0)), vec3(2.2)) * emissive_tint(lin_albedo);
        }
        frag_color = vec4(pow(clamp(flat_col, vec3(0.0), vec3(1.0)), vec3(1.0 / 2.2)), out_alpha);
        return;
    }

    vec3 n = perturb_normal(geom_n, v_world_pos, v_uv);

    bool has_lm_uv = (u_has_lightmaps == 1) && (v_uv1.x >= -0.05) && (v_uv1.y >= -0.05);
    vec3 lm_gi = vec3(0.0);
    float lm_sun_vis = 1.0;
    vec2 lm_uv = clamp(v_uv1, vec2(0.0), vec2(1.0));
    bool game_lit = u_game_lighting == 1;
    if (has_lm_uv && game_lit) {
        lm_gi = game_lightmap(lm_uv, n);
    } else if (has_lm_uv) {
        vec3 lm_raw = texture(u_lm_irradiance, lm_uv).rgb;
        lm_gi = pow(max(lm_raw, vec3(0.0)), vec3(1.50)) * 2.25;
        lm_sun_vis = texture(u_lm_shadows, lm_uv).r;
    }

    vec3 emissive_ov = vec3(0.0);
    vec3 par_emit = vec3(0.0);
    if (u_par_on == 1) {
        // environment_parallax_layered: shade + room behind the glass (game_parallax.rs).
        float par_amount;
        lin_albedo = game_parallax(lin_albedo, v_col_lin, v_uv, v_uv2, v_world_pos, geom_n, v, par_amount);
        par_emit = lin_albedo * par_amount;
        if (!game_lit) emissive_ov = par_emit;
    } else if (u_mat_extra.w > 0.5) {
        vec4 em_ov = texture(u_emissive_overlay_tex, v_uv);
        emissive_ov = pow(max(em_ov.rgb, vec3(0.0)), vec3(2.2)) * u_emissive_overlay_tint * (em_ov.a * 2.6);
    }

    // Mode 4: Deadlock Look — Baked PBR + Lightmaps for World Architecture, Stylized NPR for Heroes & Interactive Props.
    if (u_mode == 4) {
        vec3 orm = texture(u_orm_tex, v_uv).rgb;
        float ao = mix(1.0, orm.r, 0.85);
        float metallic = clamp(clamp(orm.b * u_mat_pbr.y, 0.0, 1.0) * u_layer_cb.z + u_layer_cb.w, 0.0, 1.0);
        float raw_rough = clamp(clamp(orm.g * u_mat_pbr.x, 0.0, 1.0) * u_layer_cb.x + u_layer_cb.y, 0.05, 1.0);
        vec3 emissive = pow(max(texture(u_emissive_tex, v_uv).rgb, vec3(0.0)), vec3(2.2)) * emissive_tint(lin_albedo) * 1.45 + emissive_ov;

        bool is_env_pbr = (u_env_flags.y > 0.5 || game_lit) && (u_env_flags.z < 0.5);
        vec3 lit;

        if (is_env_pbr && game_lit) {
            // Baked Source 2 lighting: lightmap (or probes) + the runtime lights, in game units.
            vec3 irr = (has_lm_uv && u_game_debug != 12) ? lm_gi : game_probe(v_world_pos, n) * ao;
            vec3 direct = vec3(0.0);
            vec3 spec_g = vec3(0.0);
            float r_a = max(raw_rough * raw_rough, 0.002);
            vec3 f0 = mix(vec3(0.04), lin_albedo, metallic);
            float ndv = clamp(dot(n, v), 1e-3, 1.0);
            for (int i = 0; i < 24; ++i) {
                if (i >= u_gl_count) break;
                vec3 ld;
                vec3 rad = game_light(i, v_world_pos, ld);
                if (dot(rad, rad) <= 1e-12) continue;
                float sh = game_baked_shadow(i, has_lm_uv, lm_uv);
                if (!has_lm_uv && u_gl_pos[i].w > 1.5) sh = 0.0; // the moon: no lightmap shadow here
                sh *= game_dyn_shadow(i, v_world_pos + geom_n * 0.03, true);
                float ndl = max(dot(n, ld), 0.0);
                if (ndl <= 0.0 || sh <= 0.0) continue;
                vec3 li = rad * ndl * sh;
                direct += li;
                vec3 h = normalize(ld + v);
                float ndh = max(dot(n, h), 0.0);
                float a2 = r_a * r_a;
                float dd = ndh * ndh * (a2 - 1.0) + 1.0;
                float D = a2 / (3.14159265 * dd * dd);
                float vis = 0.5 / max(ndl * (ndv * (1.0 - r_a) + r_a) + ndv * (ndl * (1.0 - r_a) + r_a), 1e-5);
                vec3 F = f0 + (1.0 - f0) * pow(1.0 - max(dot(h, v), 0.0), 5.0);
                spec_g += li * D * vis * F;
            }
            if (u_use_custom_lights == 1) {
                for (int i = 0; i < 64; ++i) {
                    if (i >= u_light_count) break;
                    vec4 pd = u_light_pos_dir[i];
                    vec3 lcol = u_light_col_int[i].rgb * u_light_col_int[i].a * u_legacy_light_scale;
                    vec3 ldir;
                    float atten = 1.0;
                    if (pd.w <= 0.0) {
                        ldir = normalize(pd.xyz);
                    } else {
                        vec3 dl = pd.xyz - v_world_pos;
                        float dist = length(dl);
                        ldir = dist > 0.0001 ? dl / dist : vec3(0.0, 1.0, 0.0);
                        float ratio = clamp(1.0 - dist / max(pd.w, 0.1), 0.0, 1.0);
                        atten = ratio * ratio * ratio * spot_cone(i, ldir);
                        if (u_key_shadow_light == i + 1) atten *= sample_key_shadow(v_world_pos, geom_n, ldir);
                    }
                    direct += lcol * max(dot(n, ldir), 0.0) * atten;
                }
            }
            // Indirect energy (deferred_lighting, as RenderLock reads the game's BRDF LUT; analytic
            // fit here): the baked diffuse loses what the specular takes and gains its multiple scatter.
            vec4 ek = raw_rough * vec4(-1.0, -0.0275, -0.572, 0.022) + vec4(1.0, 0.0425, 1.04, -0.04);
            float ea = min(ek.x * ek.x, exp2(-9.28 * ndv)) * ek.x + ek.y;
            vec2 eab = vec2(-1.04, 1.04) * ea + ek.zw;
            vec3 f0e = mix(vec3(0.04), lin_albedo, metallic) * clamp(max(lin_albedo.r, max(lin_albedo.g, lin_albedo.b)) * 25.0, 0.0, 1.0);
            vec3 e_single = f0e * eab.x + eab.y;
            float e_missing = clamp(1.0 - (eab.x + eab.y), 0.0, 1.0);
            vec3 e_avg = f0e + (1.0 - f0e) * 0.047619;
            vec3 e_multi = e_single * e_avg / (1.0 - e_avg * e_missing) * e_missing;
            vec3 e_diffuse = clamp(1.0 - e_single - e_multi, 0.0, 1.0);
            // Box projected cubemaps (game_reflections.rs); rough lightmapped surfaces reflect
            // the lightmap instead. Normalized by the diffuse luminance over what the cubemap saw.
            float env_baked;
            vec3 env_rad = game_env_radiance(v_world_pos, n, v, raw_rough, env_baked);
            float lm_w = has_lm_uv ? clamp(raw_rough * 10.0 - 2.0, 0.0, 1.0) * (1.0 - metallic) : 0.0;
            if (lm_w > 0.0) {
                vec3 lm_r = game_lightmap(lm_uv, game_dominant_dir(n, v, raw_rough));
                env_rad = mix(env_rad, lm_r, lm_w);
                env_baked = mix(env_baked, dot(lm_r, vec3(0.2125, 0.7154, 0.0721)), lm_w);
            }
            float env_norm = env_baked > 1e-6 ? min(dot(irr, vec3(0.2125, 0.7154, 0.0721)) / env_baked, 1.0) : 1.0;
            vec3 spec_env = env_rad * env_norm * e_single;
            lit = lin_albedo * (1.0 - metallic) * (irr * e_diffuse + direct) + irr * e_multi + spec_g + spec_env + emissive * u_legacy_light_scale + par_emit;
            if (u_game_debug == 19) { frag_color = vec4(spec_env * 2.0, 1.0); return; }
            if (u_game_debug == 20) { float eb; lit = game_env_radiance(v_world_pos, n, v, 0.0, eb); }
            if (u_game_debug == 21) { frag_color = vec4(vec3(raw_rough), 1.0); return; }
            if (u_game_debug == 1) lit = (irr + direct) * 0.18;
            if (u_game_debug == 2) { frag_color = vec4(has_lm_uv ? vec3(fract(v_uv1 * 64.0), v_uv1.x < 0.0 ? 1.0 : 0.0) : vec3(0.0, 0.0, 1.0), 1.0); return; }
            if (u_game_debug == 3) lit = game_probe(v_world_pos, n) * 0.18;
            if (u_game_debug == 4) lit = lin_albedo / u_game_exposure * 2.0;
            if (u_game_debug == 5) lit = spec_g;
            if (u_game_debug == 6) lit = emissive * u_legacy_light_scale;
            if (u_game_debug == 7) lit = lin_albedo * (1.0 - metallic) * (irr + direct);
            if (u_game_debug == 8) lit = vec3(0.01, 0.03, 0.1);
            if (u_game_debug == 9) { frag_color = vec4(game_tonemap(vec3(0.01, 0.03, 0.1)), 1.0); return; }
            if (u_game_debug == 10) { frag_color = vec4(0.2, 0.4, 0.6, 1.0); return; }
            if (u_game_debug == 11) { frag_color = vec4(1.0, 0.8, 0.0, 1.0); return; }
            if (u_game_debug == 13) { frag_color = vec4(1.0, 0.0, 0.0, 1.0); return; }
            if (u_game_debug == 14) { frag_color = vec4(irr * 0.5, 1.0); return; }
            if (u_game_debug == 15) { frag_color = vec4(lin_albedo, 1.0); return; }
            if (u_game_debug == 16) { frag_color = vec4(direct * 0.5, 1.0); return; }
            if (u_game_debug == 17) { frag_color = vec4(spec_g * 0.5, 1.0); return; }
            if (u_game_debug == 18) { frag_color = vec4(emissive * u_legacy_light_scale * 0.5, 1.0); return; }
        } else if (is_env_pbr) {
            vec3 base_irr = has_lm_uv
                ? (lm_gi + vec3(0.014, 0.018, 0.026))
                : (mix(vec3(0.030, 0.036, 0.052), vec3(0.082, 0.098, 0.135), n.y * 0.5 + 0.5) * ao);
            vec3 diff_acc = base_irr;
            vec3 spec_acc = vec3(0.0);
            float spec_pow_e = mix(8.0, 64.0, 1.0 - raw_rough);
            vec3 spec_col_e = mix(vec3(0.82, 0.90, 0.98), lin_albedo, metallic * 0.72);
            float spec_en_e = mix(0.16, 0.72, metallic) * (1.10 - raw_rough * 0.78);

            if (u_use_custom_lights == 1) {
                bool used_shadow = false;
                for (int i = 0; i < 64; ++i) {
                    if (i >= u_light_count) break;
                    vec4 pd = u_light_pos_dir[i];
                    vec4 ci = u_light_col_int[i];
                    vec3 lcol = ci.rgb * ci.a;
                    vec3 ldir;
                    float atten = 1.0;
                    if (pd.w <= 0.0) {
                        ldir = normalize(pd.xyz);
                        atten = (u_env_flags.w > 0.5) ? 0.65 : lm_sun_vis;
                        if (!used_shadow && u_env_flags.w < 0.5) {
                            atten *= sample_shadow(v_world_pos, geom_n, ldir);
                            used_shadow = true;
                        }
                    } else {
                        vec3 diff = pd.xyz - v_world_pos;
                        float dist = length(diff);
                        ldir = dist > 0.0001 ? diff / dist : vec3(0.0, 1.0, 0.0);
                        float ratio = clamp(1.0 - dist / max(pd.w, 0.1), 0.0, 1.0);
                        atten = ratio * ratio * ratio * spot_cone(i, ldir);
                        if (u_key_shadow_light == i + 1) atten *= sample_key_shadow(v_world_pos, geom_n, ldir);
                    }
                    float ndotl = max(dot(n, ldir), 0.0);
                    float w_d = (pd.w <= 0.0) ? 0.78 : 0.72;
                    diff_acc += lcol * ndotl * atten * w_d * ao;
                    vec3 h = normalize(ldir + v);
                    float sp = pow(max(dot(n, h), 0.0), spec_pow_e);
                    spec_acc += lcol * spec_col_e * sp * spec_en_e * atten * ao;
                }
            } else {
                vec3 key_dir = normalize(vec3(0.55, 0.80, 0.68));
                float sh = (u_env_flags.w > 0.5 ? 0.65 : lm_sun_vis) * sample_shadow(v_world_pos, geom_n, key_dir);
                float ndotl = max(dot(n, key_dir), 0.0);
                diff_acc += vec3(0.62, 0.74, 0.90) * ndotl * sh * 0.75;
                vec3 h = normalize(key_dir + v);
                spec_acc += spec_col_e * pow(max(dot(n, h), 0.0), spec_pow_e) * spec_en_e * sh;
            }
            // Distant backdrops (city, the hideout tower) are lit by the sky in
            // Source 2; the LDR lightmap misses that, so add sky-coloured ambient
            // and let their lit windows carry through the haze.
            if (u_fog_params.w > 0.5) {
                float far_k = smoothstep(120.0, 420.0, length(u_cam_pos - v_world_pos));
                diff_acc += u_fog_color * 1.8 * far_k;
                emissive += emissive_ov * 2.0 * far_k;
            }
            lit = lin_albedo * diff_acc + spec_acc + emissive;
        } else {
            // ---- Deadlock pbr.vfx NPR lighting (heroes, NPCs, interactive props) ----
            float ao_n = mix(1.0, orm.r, clamp(u_dl_params3.z, 0.0, 1.0));
            float rough = raw_rough;
            float diff_sharp = clamp(1.0 - u_dl_shadow_tint.a, 0.0, 0.95);
            float wrap = u_dl_params2.x;
            float pbr_blend = u_dl_params2.y;
            float spec_steps = max(u_dl_params2.z, 1.0);
            float spec_refl = u_dl_params2.w;
            float spec_tint_k = u_dl_params3.x;
            float spec_sharp = clamp(u_dl_params.y, 0.05, 0.99);
            float rim_int = u_dl_params.x;
            float outline_str = clamp(u_dl_params.z, 0.0, 1.0);
            vec3 transmissive = pow(max(has_npr_mat ? u_npr0.rgb : u_dl_shadow_tint.rgb, vec3(0.0)), vec3(2.2));
            // No specular at full roughness (F_NO_SPECULAR_AT_FULL_ROUGHNESS).
            float spec_gate = clamp((raw_rough - 0.99608) * -255.0 + 1.0, 0.0, 1.0);

            // Ambient cube stand-in for the light-probe volume: sky above, warm ground below.
            float amb_lvl = (u_use_custom_lights == 1 ? max(u_ambient, 0.04) : 0.30) * u_dl_params3.y;
            vec3 sky_amb = vec3(0.60, 0.68, 0.82);
            if (u_fog_params.w > 0.5) {
                sky_amb = mix(sky_amb, u_fog_color / max(max(u_fog_color.r, max(u_fog_color.g, u_fog_color.b)), 0.05) * 0.75, 0.45);
            }
            sky_amb *= amb_lvl;
            vec3 ground_amb = mix(vec3(0.30, 0.27, 0.25), transmissive * 1.6, 0.35) * amb_lvl;
            vec3 horizon_amb = mix(ground_amb, sky_amb, 0.55);
            if (game_lit) {
                // Ambient cube from the map's light probes (props and characters).
                vec3 hz = vec3(v.x, 0.0, v.z);
                hz = dot(hz, hz) > 1e-6 ? normalize(hz) : vec3(0.0, 0.0, 1.0);
                sky_amb = game_probe(v_world_pos, vec3(0.0, 1.0, 0.0));
                ground_amb = game_probe(v_world_pos, vec3(0.0, -1.0, 0.0));
                horizon_amb = game_probe(v_world_pos, hz);
                if (has_lm_uv) {
                    sky_amb = lm_gi;
                    horizon_amb = lm_gi;
                    ground_amb = lm_gi * 0.6;
                }
            } else if (has_lm_uv) {
                sky_amb += lm_gi;
                horizon_amb += lm_gi;
                ground_amb += lm_gi * 0.6;
            }

            // Dielectric specular colour: luminance-normalized tinted albedo * reflectance.
            float alb_lum = dot(lin_albedo, vec3(0.2125, 0.7154, 0.0721));
            vec3 spec_tinted = mix(vec3(alb_lum), lin_albedo, spec_tint_k);
            float st_lum = dot(spec_tinted, vec3(0.2125, 0.7154, 0.0721));
            vec3 spec_diel = st_lum > 1e-4 ? spec_tinted * (spec_refl / st_lum) : spec_tinted;
            vec3 spec_col = mix(spec_diel, lin_albedo, metallic);

            vec3 direct = vec3(0.0);
            vec3 spec_acc = vec3(0.0);
            vec3 primary_dir = normalize(vec3(0.55, 0.80, 0.68));
            float primary_shadow = 1.0;
            float key_lit = game_lit ? 0.0 : 0.5;
            float best_w_g = -1.0;

            if (u_use_custom_lights == 1) {
                bool used_shadow = false;
                bool have_primary = false;
                float best_w = -1.0;
                for (int i = 0; i < 64; ++i) {
                    if (i >= u_light_count) break;
                    vec4 pd = u_light_pos_dir[i];
                    vec4 ci = u_light_col_int[i];
                    vec3 lcol = ci.rgb * ci.a * (game_lit ? u_legacy_light_scale : 1.0);
                    vec3 ldir;
                    float atten = 1.0;
                    if (pd.w <= 0.0) {
                        ldir = normalize(pd.xyz);
                        if (!used_shadow) {
                            atten = sample_shadow(v_world_pos, geom_n, ldir);
                            used_shadow = true;
                        }
                    } else {
                        vec3 diff = pd.xyz - v_world_pos;
                        float dist = length(diff);
                        ldir = dist > 0.0001 ? diff / dist : vec3(0.0, 1.0, 0.0);
                        float ratio = clamp(1.0 - dist / max(pd.w, 0.1), 0.0, 1.0);
                        atten = ratio * ratio * ratio * spot_cone(i, ldir);
                        if (u_key_shadow_light == i + 1) atten *= sample_key_shadow(v_world_pos, geom_n, ldir);
                    }
                    if (atten <= 0.0001) continue;
                    float ndl = clamp(dot(n, ldir), 0.0, 1.0);
                    float d = dl_npr_diffuse(ndl, wrap, diff_sharp, pbr_blend);
                    direct += lcol * d * atten;
                    if (ndl > 0.0) {
                        float sp = dl_npr_specular(n, ldir, v, ndl, rough, spec_steps, spec_sharp);
                        spec_acc += lcol * spec_col * sp * atten * spec_gate;
                    }
                    // Primary NPR light = strongest contribution at this point.
                    float w = dot(lcol, vec3(0.2126, 0.7152, 0.0722)) * (pd.w <= 0.0 ? 1.0 : atten);
                    if (w > best_w) {
                        best_w = w;
                        primary_dir = ldir;
                        primary_shadow = pd.w <= 0.0 ? atten : 1.0;
                        key_lit = d * atten;
                        have_primary = true;
                    }
                }
                if (!have_primary) key_lit = 0.0;
            }
            if (game_lit) {
                for (int i = 0; i < 24; ++i) {
                    if (i >= u_gl_count) break;
                    vec3 ldir;
                    vec3 lcol = game_light(i, v_world_pos, ldir);
                    if (u_gl_pos[i].w > 1.5) lcol *= has_lm_uv ? game_baked_shadow(i, true, lm_uv) : 0.0;
                    else lcol *= game_baked_shadow(i, has_lm_uv, lm_uv);
                    float lw = dot(lcol, vec3(0.2126, 0.7152, 0.0722));
                    if (lw <= 1e-6) continue;
                    float ndl = clamp(dot(n, ldir), 0.0, 1.0);
                    float d = dl_npr_diffuse(ndl, wrap, diff_sharp, pbr_blend);
                    direct += lcol * d;
                    if (ndl > 0.0) {
                        spec_acc += lcol * spec_col * dl_npr_specular(n, ldir, v, ndl, rough, spec_steps, spec_sharp) * spec_gate;
                    }
                    if (lw > best_w_g) {
                        best_w_g = lw;
                        primary_dir = ldir;
                        primary_shadow = 1.0;
                        key_lit = d;
                    }
                }
            }
            if (u_use_custom_lights == 0 && !game_lit) {
                vec3 key_col = vec3(0.86, 0.80, 0.72);
                float sh = sample_shadow(v_world_pos, geom_n, primary_dir);
                float ndl = clamp(dot(n, primary_dir), 0.0, 1.0);
                float d = dl_npr_diffuse(ndl, wrap, diff_sharp, pbr_blend);
                direct = key_col * d * sh;
                key_lit = d * sh;
                primary_shadow = sh;
                if (ndl > 0.0) {
                    spec_acc = key_col * spec_col * dl_npr_specular(n, primary_dir, v, ndl, rough, spec_steps, spec_sharp) * sh * spec_gate;
                }
            }

            // Bounce diffuse (g_bNPRBounceDiffuse): the ambient is sampled along a direction
            // that steps from "ground" through "horizon facing camera" to "sky" with the
            // half-Lambert of the primary light, pulled down by AO; the shadowed half also
            // receives sky light filtered through the transmissive colour.
            float hl = 0.5 + 0.5 * dot(primary_dir, n);
            if (hl > 0.5) hl = mix(0.5, hl, primary_shadow);
            float bx = clamp(hl * ao_n * 2.0 - 0.5, 0.0, 1.0);
            float bs = dl_stair(bx, 1.0 / (1.0 - diff_sharp));
            float bq = bs + 0.5;
            float band = bq * 0.5;
            vec3 vh = vec3(v.x, 0.0, v.z);
            vh = dot(vh, vh) > 1e-6 ? normalize(vh) : vec3(0.0, 0.0, 1.0);
            vec3 bdir = band < 0.5
                ? mix(vec3(0.0, -1.0, 0.0), vh, bq)        // 45 deg below -> horizon
                : mix(vh, vec3(0.0, 1.0, 0.0), bs - 0.5);  // horizon -> 45 deg above
            vec3 bounce_amb = dl_amb_cube(normalize(bdir), ground_amb, horizon_amb, sky_amb);
            vec3 bounce = bounce_amb + sky_amb * transmissive * (1.0 - band);

            vec3 mb_ao = mix(vec3(1.0), dl_multibounce_ao(ao_n, lin_albedo), pbr_blend);
            vec3 diffuse_lit = (direct + bounce * mb_ao) * lin_albedo * (1.0 - metallic);

            // Environment specular stand-in (metals need something to reflect).
            vec3 f0 = mix(vec3(0.04), lin_albedo, metallic);
            vec3 r_dir = reflect(-v, n);
            vec3 env_amb = dl_amb_cube(r_dir, ground_amb, horizon_amb, sky_amb);
            float ndv = clamp(dot(n, v), 0.0, 1.0);
            vec3 env_spec = env_amb * f0 * (1.0 - rough * 0.75) * ao_n * spec_gate
                * clamp(pow(ndv + ao_n, rough * rough) - 1.0 + ao_n, 0.0, 1.0);

            // Rim light (g_bNPRRimLighting): lit by the light already reaching the surface.
            // The game's values: wrap 0.7, falloff 0.7, strength 2.0, and g_vRimLightUpRamp
            // (0.2, 0.2) is a hard step, so only surfaces facing up (n.y > 0.2) get it.
            const float rim_wrap = 0.7;
            const float rim_falloff = 0.7;
            float rim_k = pow(clamp((dot(n, -v) + rim_wrap) / ((1.0 + rim_wrap) * (1.0 + rim_wrap)), 0.0, 1.0), rim_falloff);
            rim_k *= step(0.2, n.y) * rim_int * 2.0 * ao_n;
            if (has_npr_mat) rim_k *= u_npr1.w; // TextureRimLightMask1
            vec3 rim = (direct + bounce) * rim_k;

            lit = diffuse_lit + rim + spec_acc + env_spec + emissive * (game_lit ? u_legacy_light_scale : 1.0);

            vec3 ink = lin_albedo * transmissive * 0.35;
            if (has_npr_mat) {
                // F_SOLID_COLOR_OUTLINE: the material's own outline colour, or none at all.
                outline_str *= max(u_npr2.w, 0.0);
                ink = pow(max(u_npr2.rgb, vec3(0.0)), vec3(2.2));
            }
            if (outline_str > 0.005 && u_mat_pbr.z < 1.5 && u_env_flags.w < 0.5) {
                float ndotv = clamp(dot(n, v), 0.0, 1.0);
                float curv = clamp(length(fwidth(n)) * 2.0, 0.0, 1.0);
                float sil = smoothstep(0.78, 0.93, 1.0 - ndotv) * (0.40 + 0.60 * curv);
                float ink_weight = mix(0.35, 0.85, 1.0 - clamp(key_lit, 0.0, 1.0));
                lit = mix(lit, ink, sil * outline_str * ink_weight);
            }
        }

        if (u_fog_params.w > 0.5 && !game_lit) {
            float dist_cam = length(u_cam_pos - v_world_pos);
            float fog_t = clamp((dist_cam - u_fog_params.x) / max(u_fog_params.y - u_fog_params.x, 1.0), 0.0, 1.0);
            float fog_f = smoothstep(0.0, 1.0, fog_t) * u_fog_params.z * (u_env_flags.w > 0.5 ? 0.35 : 1.0);
            lit = mix(lit, u_fog_color, fog_f);
        }

        float ga = (game_lit && u_mat_pbr.z < 1.5 && u_env_flags.w < 0.5 && out_alpha > 0.999) ? game_bloom_alpha(lin_albedo, emissive + par_emit) : out_alpha;
        frag_color = vec4(game_lit ? game_finish(lit, v_world_pos) : dl_tonemap(lit), ga);
        return;
    }

    // Mode 5: Stylized — flat cel bands over a paper wash. The ink contours are
    // traced afterwards in screen space by POST_QUAD_FS from the depth buffer.
    if (u_mode == 5) {
        float bands = clamp(u_st_params.x, 2.0, 5.0);
        float wash = clamp(u_st_params.y, 0.0, 1.0);
        float light = 0.0;
        if (u_use_custom_lights == 1) {
            bool used_shadow = false;
            float acc = u_ambient * 0.5;
            for (int i = 0; i < 64; ++i) {
                if (i >= u_light_count) break;
                vec4 pd = u_light_pos_dir[i];
                vec4 ci = u_light_col_int[i];
                float lum = dot(ci.rgb, vec3(0.2126, 0.7152, 0.0722)) * ci.a;
                vec3 ldir;
                float atten = 1.0;
                if (pd.w <= 0.0) {
                    ldir = normalize(pd.xyz);
                    if (!used_shadow) {
                        atten = sample_shadow(v_world_pos, geom_n, ldir);
                        used_shadow = true;
                    }
                } else {
                    vec3 diff = pd.xyz - v_world_pos;
                    float dist = length(diff);
                    ldir = dist > 0.0001 ? diff / dist : vec3(0.0, 1.0, 0.0);
                    float ratio = clamp(1.0 - dist / max(pd.w, 0.1), 0.0, 1.0);
                    atten = ratio * ratio * ratio * spot_cone(i, ldir);
                    if (u_key_shadow_light == i + 1) atten *= sample_key_shadow(v_world_pos, geom_n, ldir);
                }
                acc += lum * max(dot(n, ldir) * 0.5 + 0.5, 0.0) * atten;
            }
            light = 1.0 - exp(-acc * 1.2);
        } else {
            vec3 key_dir = normalize(vec3(0.55, 0.80, 0.68));
            float sh = sample_shadow(v_world_pos, geom_n, key_dir);
            // Half-Lambert wrap so the terminator lands where an illustrator would put it.
            float hl = dot(n, key_dir) * 0.5 + 0.5;
            light = hl * hl * mix(0.45, 1.0, sh);
        }
        if (has_lm_uv) {
            light = max(light, clamp(dot(lm_gi, vec3(0.2126, 0.7152, 0.0722)) * 0.9, 0.0, 1.0));
        }
        float q = floor(clamp(light, 0.0, 0.999) * bands) / (bands - 1.0);
        float shade = mix(0.38, 1.0, clamp(q, 0.0, 1.0));
        float alb_l = dot(lin_albedo, vec3(0.2126, 0.7152, 0.0722));
        vec3 alb = mix(lin_albedo, vec3(alb_l), 0.12);
        vec3 paper = vec3(0.845, 0.807, 0.716);
        vec3 col = alb * shade;
        col = mix(col, paper * mix(0.55, 1.0, q), wash * 0.85);
        vec3 emissive_st = pow(max(texture(u_emissive_tex, v_uv).rgb, vec3(0.0)), vec3(2.2)) * emissive_tint(lin_albedo) + emissive_ov;
        col += emissive_st * 0.8;
        frag_color = vec4(pow(clamp(col, vec3(0.0), vec3(1.0)), vec3(1.0 / 2.2)), out_alpha);
        return;
    }

    vec3 base = (u_mode == 2) ? vec3(0.72, 0.74, 0.78) : lin_albedo;

    vec3 diff_acc = vec3(0.0);
    vec3 spec_acc = vec3(0.0);

    if (u_use_custom_lights == 1) {
        bool used_shadow = false;
        diff_acc += vec3(u_ambient);
        for (int i = 0; i < 64; ++i) {
            if (i >= u_light_count) break;
            vec4 pd = u_light_pos_dir[i];
            vec4 ci = u_light_col_int[i];
            vec3 lcol = ci.rgb * ci.a;
            vec3 ldir;
            float atten = 1.0;
            if (pd.w <= 0.0) {
                ldir = normalize(pd.xyz);
                if (!used_shadow) {
                    atten = sample_shadow(v_world_pos, geom_n, ldir);
                    used_shadow = true;
                }
            } else {
                vec3 diff = pd.xyz - v_world_pos;
                float dist = length(diff);
                ldir = dist > 0.0001 ? diff / dist : vec3(0.0, 1.0, 0.0);
                float ratio = clamp(1.0 - dist / max(pd.w, 0.1), 0.0, 1.0);
                atten = ratio * ratio * ratio * spot_cone(i, ldir);
                        if (u_key_shadow_light == i + 1) atten *= sample_key_shadow(v_world_pos, geom_n, ldir);
            }
            float ndotl = max(dot(n, ldir), 0.0);
            diff_acc += lcol * ndotl * atten;
            if (u_mode == 3) {
                vec3 h = normalize(ldir + v);
                float sp = pow(max(dot(n, h), 0.0), 32.0) * 0.45;
                spec_acc += lcol * sp * atten;
            }
        }
    } else {
        vec3 key_dir = normalize(vec3(0.6, 0.85, 0.7));
        vec3 fill_dir = normalize(vec3(-0.7, 0.4, 0.3));
        vec3 rim_dir = normalize(vec3(0.0, 0.6, -0.8));
        float sh = sample_shadow(v_world_pos, geom_n, key_dir);
        float key = max(dot(n, key_dir), 0.0) * sh;
        float fill = max(dot(n, fill_dir), 0.0) * 0.38;
        float rim = pow(1.0 - max(dot(n, v), 0.0), 2.5) * max(dot(n, rim_dir) * 0.5 + 0.5, 0.0) * 0.45;
        diff_acc = vec3(0.22, 0.24, 0.29) + vec3(1.0, 0.96, 0.90) * key + vec3(0.65, 0.78, 1.0) * fill + vec3(0.95, 0.75, 0.5) * rim;
        if (u_mode == 3) {
            vec3 half_v = normalize(key_dir + v);
            float spec = pow(max(dot(n, half_v), 0.0), 36.0) * 0.45;
            float fres = pow(1.0 - max(dot(n, v), 0.0), 4.0) * 0.25;
            spec_acc = vec3(1.0, 0.96, 0.9) * (spec + fres) * sh;
        }
    }

    vec3 emissive_std = (u_mode != 2)
        ? pow(max(texture(u_emissive_tex, v_uv).rgb, vec3(0.0)), vec3(2.2)) * emissive_tint(lin_albedo) * 1.35 + emissive_ov
        : vec3(0.0);
    vec3 col = base * diff_acc + spec_acc + emissive_std;
    if (u_mode == 3) {
        if (has_lm_uv) {
            col += base * lm_gi * 0.85;
        } else {
            vec3 hemi = mix(vec3(0.04, 0.04, 0.05), vec3(0.11, 0.14, 0.19), n.y * 0.5 + 0.5);
            col += base * hemi;
        }
        if (u_fog_params.w > 0.5) {
            float dist_cam = length(u_cam_pos - v_world_pos);
            float fog_t = clamp((dist_cam - u_fog_params.x) / max(u_fog_params.y - u_fog_params.x, 1.0), 0.0, 1.0);
            float fog_f = smoothstep(0.0, 1.0, fog_t) * u_fog_params.z * (u_env_flags.w > 0.5 ? 0.35 : 1.0);
            col = mix(col, u_fog_color, fog_f);
        }
        col = (col * (2.51 * col + 0.03)) / (col * (2.43 * col + 0.59) + 0.14);
    }

    col = pow(max(col, vec3(0.0)), vec3(1.0 / 2.2));
    frag_color = vec4(col, out_alpha);
}

// Per-model timeline FX (Editor "Effects" clips). Zero uniforms = identity.
uniform vec4 u_mfx0;   // exposure EV, contrast-1, saturation-1, temperature
uniform vec4 u_mfx1;   // tint rgb, tint strength
uniform float u_mfx_hue; // degrees

vec3 apply_model_fx(vec3 c) {
    c *= exp2(u_mfx0.x);
    c = (c - 0.5) * (1.0 + u_mfx0.y) + 0.5;
    float l = dot(c, vec3(0.2126, 0.7152, 0.0722));
    c = mix(vec3(l), c, 1.0 + u_mfx0.z);
    c += vec3(u_mfx0.w * 0.08, 0.0, -u_mfx0.w * 0.08);
    if (abs(u_mfx_hue) > 0.01) {
        float y = dot(c, vec3(0.299, 0.587, 0.114));
        float ci = dot(c, vec3(0.596, -0.274, -0.322));
        float cq = dot(c, vec3(0.211, -0.523, 0.312));
        float a = radians(u_mfx_hue);
        float i2 = ci * cos(a) - cq * sin(a);
        float q2 = ci * sin(a) + cq * cos(a);
        c = vec3(y + 0.956 * i2 + 0.621 * q2, y - 0.272 * i2 - 0.647 * q2, y - 1.106 * i2 + 1.703 * q2);
    }
    c = mix(c, c * u_mfx1.rgb, clamp(u_mfx1.a, 0.0, 1.0));
    return max(c, vec3(0.0));
}

void main() {
    shade_main();
    frag_color.rgb = apply_model_fx(frag_color.rgb);
}
"#;

pub(super) const SKYBOX_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
uniform mat4 u_sky_vp;
out vec3 v_dir;
void main() {
    v_dir = a_pos;
    vec4 pos = u_sky_vp * vec4(a_pos, 1.0);
    gl_Position = pos.xyww;
}
"#;

pub(super) const SKYBOX_FS: &str = r#"#version 330 core
in vec3 v_dir;
uniform samplerCube u_skybox;
uniform int u_mode;
// GAME_VIGNETTE
out vec4 frag_color;
void main() {
    vec3 d = normalize(v_dir);
    if (u_sky_par.z > 0.5) {
        // Game-lit map: the HDR sky through the game's exposure, vignette and filmic curve.
        frag_color = vec4(game_tonemap(game_sky_hdr(d, 0.0) * u_sky_par.x * game_vignette()), 1.0);
        return;
    }
    vec3 sample_d = vec3(-d.z, d.y, d.x);
    vec3 c = texture(u_skybox, sample_d).rgb;
    float h = clamp(d.y * 0.5 + 0.5, 0.0, 1.0);
    vec3 dusk_grad = mix(vec3(0.030, 0.040, 0.065), vec3(0.014, 0.019, 0.034), smoothstep(0.45, 0.92, h));
    vec3 lin = pow(max(c, vec3(0.0)), vec3(1.15)) * 2.4 + dusk_grad * 0.85;
    lin *= game_vignette();
    if (u_mode == 2) {
        lin = vec3(dot(lin, vec3(0.299, 0.587, 0.114)));
    } else if (u_mode == 5) {
        // Stylized: faded watercolor wash of the sky over paper.
        float l = dot(lin, vec3(0.299, 0.587, 0.114));
        lin = mix(vec3(0.845, 0.807, 0.716), mix(vec3(l), lin, 0.45), 0.30);
    }
    frag_color = vec4(pow(clamp(lin, vec3(0.0), vec3(1.0)), vec3(1.0 / 2.2)), 1.0);
}
"#;

pub(super) const PARTICLE_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec4 a_color;
layout(location = 2) in float a_size;

uniform mat4 u_vp;
uniform float u_proj_scale;

out vec4 v_color;

void main() {
    vec4 clip = u_vp * vec4(a_pos, 1.0);
    gl_Position = clip;
    gl_PointSize = clamp((a_size * u_proj_scale) / max(clip.w, 0.1), 2.0, 200.0);
    v_color = a_color;
}
"#;

pub(super) const PARTICLE_FS: &str = r#"#version 330 core
in vec4 v_color;
uniform sampler2D u_sprite;
uniform int u_has_tex;
out vec4 frag_color;

void main() {
    vec2 uv = gl_PointCoord;
    float d = length(uv - vec2(0.5)) * 2.0;
    float radial = clamp(1.0 - d * d, 0.0, 1.0);
    if (u_has_tex == 1) {
        vec4 texel = texture(u_sprite, uv);
        float mask = max(texel.a, dot(texel.rgb, vec3(0.333))) * radial;
        frag_color = vec4(texel.rgb * v_color.rgb, mask * v_color.a);
    } else {
        frag_color = vec4(v_color.rgb, radial * radial * v_color.a);
    }
    if (frag_color.a < 0.01) discard;
}
"#;

pub(super) const LINE_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
uniform mat4 u_vp;
void main() {
    gl_Position = u_vp * vec4(a_pos, 1.0);
}
"#;

pub(super) const LINE_FS: &str = r#"#version 330 core
uniform vec4 u_color;
out vec4 frag_color;
void main() {
    frag_color = u_color;
}
"#;

pub(super) const QUAD_VS: &str = r#"#version 330 core
out vec2 v_uv;
void main() {
    vec2 pos[6] = vec2[](
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)
    );
    vec2 p = pos[gl_VertexID];
    v_uv = p * 0.5 + 0.5;
    gl_Position = vec4(p, 0.0, 1.0);
}
"#;

pub(super) const BG_QUAD_VS: &str = r#"#version 330 core
out vec2 v_uv;
void main() {
    vec2 pos[6] = vec2[](
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)
    );
    vec2 p = pos[gl_VertexID];
    v_uv = vec2(p.x * 0.5 + 0.5, 1.0 - (p.y * 0.5 + 0.5));
    gl_Position = vec4(p, 0.0, 1.0);
}
"#;

pub(super) const QUAD_FS: &str = r#"#version 330 core
in vec2 v_uv;
uniform sampler2D u_tex;
out vec4 frag_color;
void main() {
    frag_color = texture(u_tex, v_uv);
}
"#;

/// World-space flat image panel (Blender-like photo plane behind the character).
/// Builds a quad from a centre + right/up world vectors so it is depth-tested
/// against the scene and the character can stand in front of it.
pub(super) const BG_PANEL_VS: &str = r#"#version 330 core
uniform mat4 u_vp;
uniform vec3 u_center;
uniform vec3 u_right;
uniform vec3 u_up;
out vec2 v_uv;
void main() {
    vec2 c[6] = vec2[](
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)
    );
    vec2 p = c[gl_VertexID];
    v_uv = vec2(p.x * 0.5 + 0.5, 1.0 - (p.y * 0.5 + 0.5));
    vec3 world = u_center + u_right * p.x + u_up * p.y;
    gl_Position = u_vp * vec4(world, 1.0);
}
"#;

pub(super) const POST_QUAD_FS: &str = r#"#version 330 core
in vec2 v_uv;
uniform sampler2D u_tex;
uniform int u_fx_active;
uniform vec2 u_texel;
uniform vec4 u_grade;    // exposure, contrast, saturation, temperature
uniform vec4 u_fx;       // bloom, vignette, grain, chromatic_aberration
uniform vec3 u_frame_fx; // letterbox, fade_alpha, seed
// Color page grade (applied last, on the finished Editor image).
uniform int u_cg_on;
uniform sampler3D u_lut;
uniform float u_lut_size;
uniform vec4 u_cfx0;     // sharpen, glow, glow_threshold, grain
uniform vec4 u_cfx1;     // vignette, vignette_softness, wipe_x (0 = off), unused
// Stylized ink contours (RenderMode::Stylized).
uniform vec4 u_ink;      // x = active, y = line width px, z = strength, w = detail lines
uniform vec3 u_ink_color;
uniform vec2 u_near_far;
uniform sampler2D u_depth;
// Screen-space ambient occlusion (Deadlock look): x = active, y = radius (m),
// z = strength, w = projection scale (pixels per metre at 1 m).
uniform vec4 u_ssao;
out vec4 frag_color;

// 1 / linear view depth. Affine in screen space across planar surfaces, so its
// Laplacian is ~0 on flat faces (even at grazing angles) and spikes only on
// silhouettes and creases.
float inv_depth(vec2 uv) {
    float d = texture(u_depth, uv).r;
    float z = d * 2.0 - 1.0;
    float n = u_near_far.x;
    float f = u_near_far.y;
    float lin = (2.0 * n * f) / (f + n - z * (f - n));
    return 1.0 / max(lin, 1e-4);
}

float lin_depth(vec2 uv) {
    return 1.0 / inv_depth(uv);
}

// Crease-only SSAO from the depth buffer. Each tap is paired with its mirror: on a
// plane 1/z is affine in screen space, so the pair's harmonic mean equals the centre
// depth and flat or grazing surfaces never self-occlude; concave corners (where the
// pair sits in front of the centre) do.
float ssao_factor() {
    float raw = texture(u_depth, v_uv).r;
    if (raw >= 0.99999) return 1.0;
    float zc = lin_depth(v_uv);
    float radius = u_ssao.y;
    float r_px = clamp(radius * u_ssao.w / max(zc, 1e-3), 3.0, 80.0);
    // 4x4 interleaved rotation so the pattern does not band.
    vec2 ip = mod(floor(gl_FragCoord.xy), 4.0);
    float rot = (ip.x * 4.0 + ip.y) * 0.3927 + 0.15;
    float occ = 0.0;
    float wsum = 0.0;
    const int N = 8;
    for (int i = 0; i < N; ++i) {
        float t = (float(i) + 0.5) / float(N);
        float ang = rot + float(i) * 2.39996;
        float rr = r_px * mix(0.25, 1.0, t);
        vec2 off = vec2(cos(ang), sin(ang)) * rr * u_texel;
        float za = lin_depth(v_uv + off);
        float zb = lin_depth(v_uv - off);
        float z_plane = 2.0 / (1.0 / max(za, 1e-4) + 1.0 / max(zb, 1e-4));
        float crease = zc - z_plane;               // > 0: neighbours in front of us
        float near_gap = zc - min(za, zb);
        float range = clamp(radius * 1.5 / max(near_gap, 1e-4), 0.0, 1.0);
        occ += clamp((crease - 0.02 * radius) / (radius * 0.35), 0.0, 1.0) * range;
        wsum += 1.0;
    }
    float ao = 1.0 - occ / wsum;
    return clamp(1.0 - (1.0 - ao) * u_ssao.z, 0.0, 1.0);
}

float luma_at(vec2 uv) {
    return dot(texture(u_tex, uv).rgb, vec3(0.2126, 0.7152, 0.0722));
}

float ink_mask() {
    vec2 o = u_texel * u_ink.y;
    float c = inv_depth(v_uv);
    float l = inv_depth(v_uv - vec2(o.x, 0.0));
    float r = inv_depth(v_uv + vec2(o.x, 0.0));
    float d = inv_depth(v_uv - vec2(0.0, o.y));
    float u = inv_depth(v_uv + vec2(0.0, o.y));
    float dl = inv_depth(v_uv + vec2(-o.x, -o.y));
    float dr = inv_depth(v_uv + vec2(o.x, -o.y));
    float ul = inv_depth(v_uv + vec2(-o.x, o.y));
    float ur = inv_depth(v_uv + vec2(o.x, o.y));
    float near_w = max(max(max(c, l), max(r, d)), max(max(u, dl), max(max(dr, ul), ur)));
    float lap_x = abs(l + r + d + u - 4.0 * c);
    float lap_d = abs(dl + dr + ul + ur - 4.0 * c);
    // Normalize by the nearest sample so both sides of a silhouette ink evenly.
    float e = max(lap_x, lap_d * 0.5) / max(near_w, 1e-6);
    float depth_edge = smoothstep(0.005, 0.025, e);

    float detail = 0.0;
    if (u_ink.w > 0.001) {
        vec2 t = u_texel * max(u_ink.y * 0.75, 0.75);
        float a = luma_at(v_uv + vec2(-t.x, t.y));
        float b = luma_at(v_uv + vec2(0.0, t.y));
        float cc = luma_at(v_uv + vec2(t.x, t.y));
        float dd = luma_at(v_uv + vec2(-t.x, 0.0));
        float ff = luma_at(v_uv + vec2(t.x, 0.0));
        float g = luma_at(v_uv + vec2(-t.x, -t.y));
        float h = luma_at(v_uv + vec2(0.0, -t.y));
        float i = luma_at(v_uv + vec2(t.x, -t.y));
        float gx = (cc + 2.0 * ff + i) - (a + 2.0 * dd + g);
        float gy = (a + 2.0 * b + cc) - (g + 2.0 * h + i);
        detail = smoothstep(0.22, 0.55, length(vec2(gx, gy))) * u_ink.w;
    }
    return clamp(max(depth_edge, detail), 0.0, 1.0) * u_ink.z;
}

float rand2(vec2 co) {
    return fract(sin(dot(co, vec2(12.9898, 78.233))) * 43758.5453);
}

vec3 editor_stage() {
    vec2 centered = v_uv - vec2(0.5);
    float ca = u_fx.w * 0.007;
    vec2 ca_off = centered * ca;

    float r = texture(u_tex, v_uv + ca_off).r;
    float g = texture(u_tex, v_uv).g;
    float b = texture(u_tex, v_uv - ca_off).b;
    vec3 col = vec3(r, g, b);

    if (u_fx.x > 0.01) {
        vec3 glow = vec3(0.0);
        for (int ox = -1; ox <= 1; ++ox) {
            for (int oy = -1; oy <= 1; ++oy) {
                vec3 s = texture(u_tex, v_uv + vec2(ox, oy) * u_texel * 4.5).rgb;
                float lum = dot(s, vec3(0.2126, 0.7152, 0.0722));
                glow += s * smoothstep(0.48, 1.0, lum);
            }
        }
        col += (glow / 9.0) * u_fx.x * 1.15;
    }

    // Exposure, contrast, saturation, warm/cool temperature
    col *= pow(2.0, u_grade.x);
    col = (col - 0.5) * u_grade.y + 0.5;
    float luma = dot(col, vec3(0.2126, 0.7152, 0.0722));
    col = mix(vec3(luma), col, u_grade.z);
    col += vec3(u_grade.w * 0.08, 0.0, -u_grade.w * 0.08);

    // Vignette
    if (u_fx.y > 0.001) {
        float dist = length(centered) * 1.414;
        col *= 1.0 - smoothstep(0.35, 1.15, dist) * u_fx.y * 0.85;
    }

    // Film grain
    if (u_fx.z > 0.001) {
        float n = (rand2(v_uv * 512.0 + vec2(u_frame_fx.y, u_frame_fx.z)) - 0.5) * u_fx.z;
        col += vec3(n);
    }
    return col;
}

vec3 color_stage(vec3 col) {
    // Sharpen: add back the high-pass of the source around this pixel.
    if (u_cfx0.x > 0.001) {
        vec3 c0 = texture(u_tex, v_uv).rgb;
        vec3 blur = (texture(u_tex, v_uv + vec2(u_texel.x, 0.0)).rgb
                   + texture(u_tex, v_uv - vec2(u_texel.x, 0.0)).rgb
                   + texture(u_tex, v_uv + vec2(0.0, u_texel.y)).rgb
                   + texture(u_tex, v_uv - vec2(0.0, u_texel.y)).rgb) * 0.25;
        col += (c0 - blur) * u_cfx0.x * 1.5;
    }
    // Glow: soft bright-pass bloom from the source.
    if (u_cfx0.y > 0.001) {
        vec3 glow = vec3(0.0);
        float wsum = 0.0;
        for (int ox = -2; ox <= 2; ++ox) {
            for (int oy = -2; oy <= 2; ++oy) {
                float w = 1.0 / (1.0 + float(ox * ox + oy * oy));
                vec3 s = texture(u_tex, v_uv + vec2(ox, oy) * u_texel * 6.0).rgb;
                float lum = dot(s, vec3(0.2126, 0.7152, 0.0722));
                glow += s * smoothstep(u_cfx0.z, min(u_cfx0.z + 0.3, 1.0), lum) * w;
                wsum += w;
            }
        }
        col += (glow / wsum) * u_cfx0.y;
    }
    // Per-pixel grade: baked node chain (LUTs, wheels, curves, qualifiers).
    vec3 c = clamp(col, 0.0, 1.0);
    float n = max(u_lut_size, 2.0);
    vec3 coord = c * ((n - 1.0) / n) + 0.5 / n;
    col = texture(u_lut, coord).rgb;
    if (u_cfx1.x > 0.001) {
        float dist = length(v_uv - vec2(0.5)) * 1.414;
        float inner = 1.0 - clamp(u_cfx1.y, 0.05, 1.0);
        col *= 1.0 - smoothstep(inner * 0.9, 1.15, dist) * u_cfx1.x;
    }
    if (u_cfx0.w > 0.001) {
        float g = rand2(v_uv * 731.0 + vec2(u_frame_fx.z * 1.7, u_frame_fx.z)) - 0.5;
        float l = dot(col, vec3(0.2126, 0.7152, 0.0722));
        // Film-like: grain strongest in the mid-tones.
        col += vec3(g) * u_cfx0.w * (0.35 + 0.65 * (1.0 - abs(l * 2.0 - 1.0)));
    }
    return col;
}

void main() {
    bool ink_on = u_ink.x > 0.5;
    bool ssao_on = u_ssao.x > 0.5;
    bool gbloom_on = u_gbloom_par.x > 0.5;
    if (u_fx_active == 0 && u_cg_on == 0 && !ink_on && !ssao_on && !gbloom_on) {
        frag_color = vec4(texture(u_tex, v_uv).rgb, 1.0);
        return;
    }
    if (u_fx_active == 1 && u_frame_fx.x > 0.001 && (v_uv.y < u_frame_fx.x || v_uv.y > 1.0 - u_frame_fx.x)) {
        frag_color = vec4(0.0, 0.0, 0.0, 1.0);
        return;
    }

    vec3 col = u_fx_active == 1 ? editor_stage() : texture(u_tex, v_uv).rgb;
    if (gbloom_on) col = game_bloom(col);
    if (ssao_on) {
        col *= ssao_factor();
    }
    if (ink_on) {
        // Ink goes down before grading so Color page / Post-FX treat it like part of the drawing.
        col = mix(col, u_ink_color, ink_mask());
    }
    float wipe = u_cfx1.z;
    bool before = wipe > 0.0 && v_uv.x < wipe;
    if (u_cg_on == 1 && !before) {
        col = color_stage(col);
    }
    if (u_fx_active == 1) {
        col *= u_frame_fx.y;
    }
    if (u_cg_on == 1 && wipe > 0.0 && abs(v_uv.x - wipe) < u_texel.x * 1.5) {
        col = vec3(1.0, 0.78, 0.25);
    }
    frag_color = vec4(clamp(col, 0.0, 1.0), 1.0);
}
"#;

pub(super) const PICK_FS: &str = r#"#version 330 core
in vec2 v_uv;
uniform float u_prim_id;
out vec4 frag_color;
void main() {
    frag_color = vec4(v_uv.x, v_uv.y, u_prim_id, 1.0);
}
"#;

pub(super) const SHADOW_FS: &str = r#"#version 330 core
void main() {}
"#;

