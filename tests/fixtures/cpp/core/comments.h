// Copyright (c) 2026 docatlas
// NOLINT
#pragma once

namespace Demo::Core {

// =====================================
// Section Header
// =====================================

// Line 1 of comment.
// Line 2 of comment.
// clang-format off
[[deprecated("Use NewApi.")]] void OldApi();
// clang-format on

[[deprecated]] void BareDeprecated();

/* Non-starred block comment
   second line */
void BlockCommented();

/// Leading comment.
int CombinedComment = 1; // Trailing note.

}
