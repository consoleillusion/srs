//! The system schemas, built into the binary so it needs no files of SRS's own.

/// Each system schema file: its import path and text.
pub const SYSTEM_SCHEMAS: [(&str, &str); 8] = [
    (
        "src/schema/system/audit_log.yaml",
        include_str!("../../../src/schema/system/audit_log.yaml"),
    ),
    (
        "src/schema/system/auth_limit.yaml",
        include_str!("../../../src/schema/system/auth_limit.yaml"),
    ),
    (
        "src/schema/system/key.yaml",
        include_str!("../../../src/schema/system/key.yaml"),
    ),
    (
        "src/schema/system/request_nonce.yaml",
        include_str!("../../../src/schema/system/request_nonce.yaml"),
    ),
    (
        "src/schema/system/schema.yaml",
        include_str!("../../../src/schema/system/schema.yaml"),
    ),
    (
        "src/schema/system/user.yaml",
        include_str!("../../../src/schema/system/user.yaml"),
    ),
    (
        "src/schema/system/user_group.yaml",
        include_str!("../../../src/schema/system/user_group.yaml"),
    ),
    (
        "src/schema/system/user_role.yaml",
        include_str!("../../../src/schema/system/user_role.yaml"),
    ),
];
