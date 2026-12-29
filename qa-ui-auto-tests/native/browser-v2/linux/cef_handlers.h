// Reference handling for both direct CEF callbacks and nested Views structs.
#pragma once

#include "include/capi/cef_base_capi.h"

#include <atomic>
#include <cstddef>
#include <type_traits>

namespace qa {
template <class T>
cef_base_ref_counted_t& reference(T* object) {
  static_assert(std::is_standard_layout_v<T>);
  if constexpr (std::is_same_v<T, cef_base_ref_counted_t>) {
    return *object;
  } else {
    static_assert(offsetof(T, base) == 0);
    return reference(&object->base);
  }
}

template <class T>
void drop(T* ref) {
  if (ref) {
    auto& base = reference(ref);
    base.release(&base);
  }
}

template <class T>
T* retain(T* ref) {
  auto& base = reference(ref);
  base.add_ref(&base);
  return ref;
}

template <class T>
struct Handler {
  T api{};
  std::atomic_int references{1};

  static Handler* instance(cef_base_ref_counted_t* base) {
    static_assert(std::is_standard_layout_v<Handler> && offsetof(Handler, api) == 0);
    return reinterpret_cast<Handler*>(base);
  }

  Handler() {
    auto& base = reference(&api);
    base.size = sizeof(T);
    base.add_ref = [](auto* base) { ++instance(base)->references; };
    base.release = [](auto* base) -> int {
      auto* current = instance(base);
      if (--current->references != 0) return 0;
      delete current;
      return 1;
    };
    base.has_one_ref = [](auto* base) -> int { return instance(base)->references == 1; };
    base.has_at_least_one_ref = [](auto* base) -> int {
      return instance(base)->references > 0;
    };
  }
};
}  // namespace qa
