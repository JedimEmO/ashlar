//! Landmark-anchored rigid socket attachments (weapons, shields, helmets,
//! backpacks, scabbards, rings).

use ashlar_people::{
    HairClipMode, MaterialBinding, SocketId, SocketTable, compute_mikktspace_tangents,
    compute_smooth_normals,
};
use glam::{Quat, Vec2, Vec3, Vec4};

/// Rigid prop / weapon / shield mesh mounted to a canonical [`SocketId`].
#[derive(Clone, Debug)]
pub struct SocketAttachment {
    /// Attachment name (e.g. `"iron_longsword"`, `"oak_kite_shield"`).
    pub name: String,
    /// Target canonical socket.
    pub socket: SocketId,
    /// Optional local grip/mount translation offset in socket space.
    pub local_offset: Vec3,
    /// Optional local grip/mount rotation in socket space.
    pub local_rotation: Quat,
    /// Hair interaction mode (e.g. socketed helmets).
    pub hair_mode: HairClipMode,
    /// Local-space mesh vertex positions.
    pub positions: Vec<Vec3>,
    /// Primary UV coordinates.
    pub uvs: Vec<Vec2>,
    /// Triangle indices.
    pub indices: Vec<u32>,
    /// Material binding (e.g. `"steel:blade"`).
    pub material: MaterialBinding,
}

/// Fitted rigid socket attachment resolved against a character's [`SocketTable`].
#[derive(Clone, Debug)]
pub struct FittedAttachment {
    /// Attachment name.
    pub name: String,
    /// Canonical socket ID.
    pub socket: SocketId,
    /// Parent skeleton bone index this rigid node is parented under.
    pub parent_bone: u16,
    /// Translation relative to `parent_bone` (for Bevy/glTF parenting).
    pub bone_local_translation: Vec3,
    /// Rotation relative to `parent_bone`.
    pub bone_local_rotation: Quat,
    /// Mesh positions in attachment local space.
    pub positions: Vec<Vec3>,
    /// Unit vertex normals.
    pub normals: Vec<Vec3>,
    /// `MikkTSpace` vertex tangents.
    pub tangents: Vec<Vec4>,
    /// Primary UV coordinates.
    pub uvs: Vec<Vec2>,
    /// Triangle indices.
    pub indices: Vec<u32>,
    /// Material binding.
    pub material: MaterialBinding,
}

/// Resolve a [`SocketAttachment`] against `sockets`, returning `None` if the
/// character's pack does not define that socket.
pub fn fit_socket_attachment(
    attachment: &SocketAttachment,
    sockets: &SocketTable,
) -> Option<FittedAttachment> {
    let solved = sockets.get(attachment.socket)?;
    let normals = compute_smooth_normals(&attachment.positions, &attachment.indices);
    let tangents = compute_mikktspace_tangents(
        &attachment.positions,
        &normals,
        &attachment.uvs,
        &attachment.indices,
    );

    let bone_local_translation =
        solved.local_translation + solved.local_rotation * attachment.local_offset;
    let bone_local_rotation = (solved.local_rotation * attachment.local_rotation).normalize();

    Some(FittedAttachment {
        name: attachment.name.clone(),
        socket: attachment.socket,
        parent_bone: solved.parent_bone,
        bone_local_translation,
        bone_local_rotation,
        positions: attachment.positions.clone(),
        normals,
        tangents,
        uvs: attachment.uvs.clone(),
        indices: attachment.indices.clone(),
        material: attachment.material.clone(),
    })
}
