#pragma once
namespace Eng::Core {
// Exported class.
class ENG_CORE_API Widget {
public:
    ENG_NODISCARD ENG_FORCEINLINE int Id() const noexcept { return id_; }
    ENG_NODISCARD_MSG("check result") bool Ready() const;
private:
    int id_ = 0;
};
}
