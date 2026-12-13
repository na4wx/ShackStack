// The part of Boost.MultiIndex that the candidate search in JS8.cpp uses: one set
// of values seen in several sorted orders. Orders are rebuilt when needed. Values
// that are not numbers sort last in every order.
#pragma once
#include <algorithm>
#include <cmath>
#include <cstddef>
#include <functional>
#include <numeric>
#include <tuple>
#include <type_traits>
#include <utility>
#include <vector>

namespace boost::multi_index {
template <class T> struct tag { using type = T; };
template <auto Member> struct key { static constexpr auto member = Member; };
template <class Tag, class Key, class Compare = std::less<>> struct ordered_non_unique {
  using tag_type = typename Tag::type;
  using key_type = Key;
  using compare = Compare;
};
template <class Tag, class Key, class Compare = std::less<>>
struct ranked_non_unique : ordered_non_unique<Tag, Key, Compare> {};
template <class... Index> struct indexed_by {};

template <class T, class Spec> class multi_index_container;

template <class T, class... Index>
class multi_index_container<T, indexed_by<Index...>>
{
  template <class Spec>
  class View
  {
    multi_index_container & owner;
    std::vector<std::size_t> order;

    static auto value(T const & item) { return item.*(Spec::key_type::member); }
    static bool before(float a, float b)
    {
      if (std::isnan(a)) return false;
      if (std::isnan(b)) return true;
      return typename Spec::compare{}(a, b);
    }
    void refresh()
    {
      if (!dirty) return;
      order.resize(owner.items.size());
      std::iota(order.begin(), order.end(), std::size_t{0});
      std::stable_sort(order.begin(), order.end(), [this](std::size_t a, std::size_t b)
      {
        return before(value(owner.items[a]), value(owner.items[b]));
      });
      dirty = false;
    }

  public:
    bool dirty = true;

    class iterator
    {
    public:
      View * view;
      std::size_t at;
      T const & operator*()  const { return view->owner.items[view->order[at]]; }
      T const * operator->() const { return &**this; }
      iterator & operator++() { ++at; return *this; }
      bool operator!=(iterator const & o) const { return at != o.at; }
      bool operator==(iterator const & o) const { return at == o.at; }
    };

    explicit View(multi_index_container & owner) : owner(owner) {}
    std::size_t size() const { return owner.items.size(); }
    iterator begin() { refresh(); return {this, 0}; }
    iterator end()   { refresh(); return {this, order.size()}; }
    iterator nth(std::size_t n) { refresh(); return {this, n}; }
    iterator lower_bound(float v)
    {
      refresh();
      auto const it = std::partition_point(order.begin(), order.end(),
        [&](std::size_t i) { return before(value(owner.items[i]), v); });
      return {this, static_cast<std::size_t>(it - order.begin())};
    }
    iterator upper_bound(float v)
    {
      refresh();
      auto const it = std::partition_point(order.begin(), order.end(),
        [&](std::size_t i) { return !before(v, value(owner.items[i])); });
      return {this, static_cast<std::size_t>(it - order.begin())};
    }
    template <class F> void modify(iterator it, F f)
    {
      auto const index = order[it.at];
      T const old = owner.items[index];
      f(owner.items[index]);
      owner.changed(old, owner.items[index]);
    }
    void erase(iterator first, iterator last)
    {
      std::vector<bool> gone(owner.items.size(), false);
      for (auto i = first.at; i < last.at; ++i) gone[order[i]] = true;
      std::size_t kept = 0;
      for (std::size_t i = 0; i < owner.items.size(); ++i)
        if (!gone[i]) owner.items[kept++] = owner.items[i];
      owner.items.erase(owner.items.begin() + kept, owner.items.end());
      owner.invalidate();
    }
    bool same(T const & a, T const & b) const { return value(a) == value(b); }
  };

  std::vector<T> items;
  std::tuple<View<Index>...> views;

  void invalidate() { std::apply([](auto &... v) { ((v.dirty = true), ...); }, views); }
  void changed(T const & a, T const & b)
  {
    std::apply([&](auto &... v) { ((v.dirty = v.dirty || !v.same(a, b)), ...); }, views);
  }

  template <class Tag, std::size_t I = 0> static constexpr std::size_t position()
  {
    using Spec = std::tuple_element_t<I, std::tuple<Index...>>;
    if constexpr (std::is_same_v<typename Spec::tag_type, Tag>) return I;
    else return position<Tag, I + 1>();
  }

public:
  multi_index_container() : views(View<Index>(*this)...) {}
  multi_index_container(multi_index_container const &) = delete;

  void clear() { items.clear(); invalidate(); }
  bool empty() const { return items.empty(); }
  template <class... A> void emplace(A &&... args)
  {
    items.emplace_back(std::forward<A>(args)...);
    invalidate();
  }
  template <class Tag> auto & get() { return std::get<position<Tag>()>(views); }
};
}
