"""Drop-in API check of a crate (OURS) against the crates it replaces: this one
against data-encoding. From glomar's `tools/gate`.

    python3 -I tools/api_compat.py [--allow FILE] [--extra] OURS.json REF.json...

Each JSON is rustdoc's `--output-format json` for one crate. Every public
item of a REF (by its public path, re-exports included) must exist in
OURS with the same kind and signature: functions, methods, associated
items, constants, statics, type aliases, struct fields, enum variants and
trait members, plus every trait impl of a REF type (Send and Sync
included; blanket, `!Send`, `!Sync` and `Drop` impls excluded) and every
impl of a REF trait.

Signatures are compared after normalization: crate-relative paths, generic
parameters renamed by position, bounds flattened into one sorted list,
lifetimes other than 'static dropped. Parameter names are ignored, and
`pub type X = Y;` counts as a re-export of `Y`. A type a REF defines in a
private module matches any type, as callers cannot name it, and a type a
REF takes from another crate matches one of ours with the same name, which
replaces it (russh's `keys::PrivateKey` is ssh-key's).
Compatible differences pass: OURS gaining `const fn`, having fewer
bounds, `?Sized` or bounds the REF's imply (`RngCore` for rand's `Rng`),
a default body for a required trait method, naming a type by another of
its paths, `Self` for the type it names, a method reached through `Deref`
(as method calls find it), a `From` or `TryFrom` impl for the `Into` or
`TryInto` it provides, and `static` for a REF `const` or back (ring
declares its algorithms `static`, aws-lc-rs `const`; no crate can match
both, and `&ALGORITHM` works with either).

A difference listed in the allow file (`<crate> <path> <reason>`, crate
as rustdoc names it, e.g. `aws_lc_rs`, and a
path ending in `::*` covers a subtree) is reported but does not fail the
check; an entry that waives nothing fails it. `--extra` also lists items
of OURS no REF has.
"""

import json
import re
import sys

AUTO_TRAITS = {"Send", "Sync"}
# A type in a private module, rendered `{?Name}` and escaped by re.escape.
UNNAMEABLE = re.compile(r"\\\{\\\?\w+\\\}")
# A type from another crate, rendered `{!Name}`: escaped, and as printed.
EXTERNAL = re.compile(r"\\\{!(\w+)\\\}")
PRINTED_EXTERNAL = re.compile(r"\{!(\w+)\}")


class Crate:
    def __init__(self, path, prefer=frozenset()):
        with open(path) as f:
            doc = json.load(f)
        self.index = doc["index"]
        self.paths = doc["paths"]
        root = self.index[str(doc["root"])]
        self.name = root["name"]
        version = doc.get("crate_version")
        self.label = f"{self.name} {version}" if version else self.name
        # Public path of every reachable item id, as signatures name it: one in
        # `prefer` (the REF's paths, for an item re-exported twice), else the
        # shortest, aliases last.
        self.prefer = prefer
        self.public = {}
        self._names = {}
        self._rank = {}
        self.items = {}
        self.impls = {}
        self.deref = {}
        self._seen = set()
        self._collect_paths(str(doc["root"]), ())
        self._aliases = [
            (re.compile(rf"(?<![\w:]){re.escape('::'.join(self.public[id_]))}(?!\w)"), names)
            for id_, names in self._names.items() if len(names) > 1
        ]
        self._seen.clear()
        self._walk(str(doc["root"]), ())

    def _module_entries(self, module_id, prefix):
        for child in self.index[module_id]["inner"]["module"]["items"]:
            item = self.index.get(str(child))
            if item is None or item["visibility"] != "public":
                continue
            if "use" in item["inner"]:
                use = item["inner"]["use"]
                target = str(use["id"]) if use["id"] is not None else None
                if target not in self.index:
                    continue
                if use["is_glob"]:
                    if "module" in self.index[target]["inner"]:
                        yield from self._module_entries(target, prefix)
                    continue
                yield target, prefix + (use["name"],)
            else:
                yield str(child), prefix + (item["name"],)

    def _collect_paths(self, module_id, prefix):
        for id_, path in self._module_entries(module_id, prefix):
            inner = self.index[id_]["inner"]
            target = alias_target(inner["type_alias"]) if "type_alias" in inner else None
            rank = ("::".join(path) not in self.prefer, target is not None, len(path), path)
            id_ = target or id_
            if "module" not in inner:
                self._names.setdefault(id_, set()).add("::".join(path))
            if id_ not in self._rank or rank < self._rank[id_]:
                self.public[id_] = path
                self._rank[id_] = rank
            if "module" in inner and (id_, path) not in self._seen:
                self._seen.add((id_, path))
                self._collect_paths(id_, path)

    def spellings(self, header):
        """`header`, and it with a type named by each of its other paths."""
        out = {header}
        for canonical, names in self._aliases:
            if canonical.search(header):
                out |= {canonical.sub(name, header) for name in names}
        return out

    def _walk(self, module_id, prefix):
        for id_, path in self._module_entries(module_id, prefix):
            if (id_, path) in self._seen:
                continue
            self._seen.add((id_, path))
            self._item(id_, path)

    def _item(self, id_, path, deprecated=False):
        item = self.index[id_]
        kind, inner = next(iter(item["inner"].items()))
        key = "::".join(path)
        deprecated |= item.get("deprecation") is not None
        r = Renderer(self)
        if kind == "module":
            self._walk(id_, path)
            return
        target = alias_target(inner) if kind == "type_alias" else None
        if target in self.index:
            self._item(target, path, deprecated)
            return
        if kind == "function":
            sig = r.function(inner, item["name"], None)
        elif kind in ("constant", "static"):
            kind = "value"
            sig = r.ty(inner["type"])
        elif kind == "type_alias":
            r.declare(inner["generics"])
            sig = f"type{r.generics(inner['generics'])} = {r.ty(inner['type'])}"
        elif kind == "macro":
            sig = "macro"
        elif kind in ("struct", "enum", "union"):
            sig = f"{kind}{Renderer(self).declare(inner['generics']).generics(inner['generics'])}"
            self._members(inner, kind, path)
            self._type_impls(inner["impls"], path)
        elif kind == "trait":
            self._trait(inner, path)
            sig = r.trait_header(inner)
        else:
            sig = kind
        self.items[key] = (kind, sig, deprecated)

    def _members(self, inner, kind, path):
        if kind == "enum":
            for vid in inner["variants"]:
                v = self.index[str(vid)]
                vk = v["inner"]["variant"]["kind"]
                if vk == "plain":
                    shape = "unit"
                elif "tuple" in vk:
                    shape = "(" + ", ".join(
                        Renderer(self).ty(self.index[str(f)]["inner"]["struct_field"])
                        if f is not None else "_" for f in vk["tuple"]) + ")"
                else:
                    shape = "{" + ", ".join(
                        self._field(f) for f in vk["struct"]["fields"]) + "}"
                self.items["::".join(path + (v["name"],))] = ("variant", shape, False)
            return
        fields = inner.get("kind", {})
        if isinstance(fields, dict) and "plain" in fields:
            for f in fields["plain"]["fields"]:
                fi = self.index[str(f)]
                self.items["::".join(path + (fi["name"],))] = ("field", self._field(f), False)
        elif isinstance(fields, dict) and "tuple" in fields:
            for i, f in enumerate(fields["tuple"]):
                if f is not None:
                    self.items["::".join(path + (str(i),))] = ("field", self._field(f), False)

    def _field(self, fid):
        f = self.index[str(fid)]
        return f"{f['name']}: {Renderer(self).ty(f['inner']['struct_field'])}"

    def _type_impls(self, impl_ids, path):
        key = "::".join(path)
        for iid in impl_ids:
            impl = self.index[str(iid)]["inner"]["impl"]
            if impl["blanket_impl"] is not None:
                continue
            if impl["trait"] is None:
                for mid in impl["items"]:
                    m = self.index[str(mid)]
                    if m["visibility"] != "public":
                        continue
                    self._assoc(m, impl, path)
                continue
            name = impl["trait"]["path"].rsplit("::", 1)[-1]
            if impl["is_synthetic"] and (name not in AUTO_TRAITS or impl["is_negative"]):
                continue
            if name in ("Drop", "StructuralPartialEq"):
                continue
            if name == "Deref":
                self._deref_target(impl, key)
            header = Renderer(self).impl_header(impl)
            if name in AUTO_TRAITS:
                # rustdoc derives these bounds from private fields.
                header = header.partition(" where ")[0]
            self.impls.setdefault(key, set()).add(header)

    def _deref_target(self, impl, key):
        for mid in impl["items"]:
            m = self.index[str(mid)]
            target = m["inner"].get("assoc_type", {}).get("type") or {}
            id_ = str(target.get("resolved_path", {}).get("id"))
            if m["name"] == "Target" and id_ in self.public:
                self.deref[key] = "::".join(self.public[id_])

    def _assoc(self, m, impl, path):
        kind, inner = next(iter(m["inner"].items()))
        r = Renderer(self)
        r.declare(impl["generics"])
        r.names["Self"] = r.ty(impl["for"])
        if kind == "function":
            sig = r.function(inner, m["name"], impl)
        elif kind == "assoc_const":
            sig = f"const {r.ty(inner['type'])}"
        elif kind == "assoc_type":
            sig = f"type = {r.ty(inner['type'])}" if inner.get("type") else "type"
        else:
            sig = kind
        key = "::".join(path + (m["name"],))
        self.items[key] = (kind, sig, m.get("deprecation") is not None)

    def _trait(self, inner, path):
        for mid in inner["items"]:
            m = self.index[str(mid)]
            kind, minner = next(iter(m["inner"].items()))
            r = Renderer(self)
            r.declare(inner["generics"])
            if kind == "function":
                sig = r.function(minner, m["name"], None)
                if minner["has_body"]:
                    sig += " (provided)"
            elif kind == "assoc_type":
                bounds = sorted(r.bound(b) for b in minner["bounds"])
                sig = "type: " + " + ".join(bounds)
            elif kind == "assoc_const":
                sig = f"const {r.ty(minner['type'])}"
            else:
                sig = kind
            self.items["::".join(path + (m["name"],))] = (kind, sig, False)
        key = "::".join(path)
        for iid in inner["implementations"]:
            impl = self.index[str(iid)]["inner"]["impl"]
            if impl["blanket_impl"] is None:
                self.impls.setdefault(key, set()).add(Renderer(self).impl_header(impl))


def alias_target(alias):
    # `pub type X = Y;` names the same type as a re-export would.
    if alias["generics"]["params"] or "resolved_path" not in alias["type"]:
        return None
    p = alias["type"]["resolved_path"]
    return str(p["id"]) if not p.get("args") else None


class Renderer:
    """Renders rustdoc types to normalized strings."""

    def __init__(self, crate):
        self.crate = crate
        self.names = {}
        self.params = 0
        self.constraints = []

    def declare(self, generics):
        for p in generics["params"]:
            kind = p["kind"]
            if "lifetime" in kind:
                continue
            if "type" in kind and kind["type"]["is_synthetic"]:
                continue
            if p["name"] not in self.names:
                self.names[p["name"]] = f"T{self.params}"
                self.params += 1
            if "type" in kind:
                for b in kind["type"]["bounds"]:
                    self._constrain(self.names[p["name"]], b)
        for w in generics["where_predicates"]:
            if "bound_predicate" in w:
                bp = w["bound_predicate"]
                for b in bp["bounds"]:
                    self._constrain(self.ty(bp["type"]), b)
            elif "eq_predicate" in w:
                ep = w["eq_predicate"]
                self.constraints.append(f"{self.ty(ep['lhs'])} = {self.term(ep['rhs'])}")
        return self

    def _constrain(self, subject, bound):
        rendered = self.bound(bound)
        if rendered:
            self.constraints.append(f"{subject}: {rendered}")

    def generics(self, generics, split=False):
        params = []
        for p in generics["params"]:
            kind = p["kind"]
            if "type" in kind and not kind["type"]["is_synthetic"]:
                params.append(self.names[p["name"]])
            elif "const" in kind:
                params.append(f"const {self.names[p['name']]}: {self.ty(kind['const']['type'])}")
        params = f"<{', '.join(params)}>" if params else ""
        where = " where " + ", ".join(sorted(set(self.constraints))) if self.constraints else ""
        return (params, where) if split else params + where

    def function(self, inner, name, impl):
        if impl is not None:
            self.declare(impl["generics"])
            self.names["Self"] = self.ty(impl["for"])
        self.declare(inner["generics"])
        h = inner["header"]
        quals = "".join(q for q, on in (("const ", h["is_const"]), ("async ", h["is_async"]),
                                        ("unsafe ", h["is_unsafe"])) if on)
        sig = inner["sig"]
        args = ", ".join(self.ty(t) for _, t in sig["inputs"])
        out = f" -> {self.ty(sig['output'])}" if sig["output"] is not None else ""
        params, where = self.generics(inner["generics"], split=True)
        return f"{quals}fn {name}{params}({args}){out}{where}"

    def trait_header(self, inner):
        self.declare(inner["generics"])
        supers = sorted(self.bound(b) for b in inner["bounds"])
        unsafe = "unsafe " if inner["is_unsafe"] else ""
        return f"{unsafe}trait{self.generics(inner['generics'])}" + (
            ": " + " + ".join(supers) if supers else "")

    def impl_header(self, impl):
        self.declare(impl["generics"])
        neg = "!" if impl["is_negative"] else ""
        trait = self.path(impl["trait"])
        params, where = self.generics(impl["generics"], split=True)
        return f"impl{params} {neg}{trait} for {self.ty(impl['for'])}{where}"

    def path(self, p):
        id_ = str(p["id"]) if p.get("id") is not None else None
        name = p["path"].rsplit("::", 1)[-1]
        if id_ in self.crate.public:
            name = "::".join(self.crate.public[id_])
        elif id_ in self.crate.index:
            name = f"{{?{name}}}"
        else:
            name = f"{{!{name}}}"
        return name + self.args(p.get("args"))

    def args(self, a):
        if not a:
            return ""
        if "angle_bracketed" in a:
            ab = a["angle_bracketed"]
            parts = [self.arg(x) for x in ab["args"]]
            parts = [x for x in parts if x is not None]
            for c in ab["constraints"]:
                b = c["binding"]
                if "equality" in b:
                    parts.append(f"{c['name']} = {self.term(b['equality'])}")
                else:
                    parts.append(f"{c['name']}: " + " + ".join(sorted(self.bound(x) for x in b["constraint"])))
            return f"<{', '.join(parts)}>" if parts else ""
        if "parenthesized" in a:
            p = a["parenthesized"]
            out = f" -> {self.ty(p['output'])}" if p["output"] is not None else ""
            return f"({', '.join(self.ty(t) for t in p['inputs'])}){out}"
        return "(..)"

    def arg(self, x):
        if x == "infer":
            return "_"
        if "lifetime" in x:
            return "'static" if x["lifetime"] == "'static" else None
        if "type" in x:
            return self.ty(x["type"])
        return self.names.get(x["const"]["expr"], x["const"]["expr"])

    def term(self, t):
        return self.ty(t["type"]) if "type" in t else t["constant"]["expr"]

    def bound(self, b):
        if "trait_bound" in b:
            tb = b["trait_bound"]
            mod = {"maybe": "?", "maybe_const": "~const "}.get(tb["modifier"], "")
            return mod + self.path(tb["trait"])
        if "outlives" in b:
            return "'static" if b["outlives"] == "'static" else ""
        return ""

    def lifetime(self, lt):
        return "'static " if lt == "'static" else ""

    def ty(self, t):
        if t is None:
            return "()"
        kind, v = next(iter(t.items()))
        if kind == "resolved_path":
            return self.path(v)
        if kind == "generic":
            return self.names.get(v, v)
        if kind == "primitive":
            return v
        if kind == "tuple":
            return "(" + ", ".join(self.ty(x) for x in v) + ")"
        if kind == "slice":
            return f"[{self.ty(v)}]"
        if kind == "array":
            return f"[{self.ty(v['type'])}; {self.names.get(v['len'], v['len'])}]"
        if kind == "borrowed_ref":
            mut = "mut " if v["is_mutable"] else ""
            return f"&{self.lifetime(v['lifetime'])}{mut}{self.ty(v['type'])}"
        if kind == "raw_pointer":
            return f"*{'mut' if v['is_mutable'] else 'const'} {self.ty(v['type'])}"
        if kind == "impl_trait":
            return "impl " + " + ".join(sorted(x for x in map(self.bound, v) if x))
        if kind == "dyn_trait":
            traits = sorted(self.path(x["trait"]) for x in v["traits"])
            return "dyn " + " + ".join(traits)
        if kind == "qualified_path":
            trait = f" as {self.path(v['trait'])}" if v["trait"] else ""
            return f"<{self.ty(v['self_type'])}{trait}>::{v['name']}"
        if kind == "function_pointer":
            s = v["sig"]
            out = f" -> {self.ty(s['output'])}" if s["output"] is not None else ""
            return f"fn({', '.join(self.ty(x) for _, x in s['inputs'])}){out}"
        if kind == "infer":
            return "_"
        return kind


def load_allow(path):
    allow = []
    if path is None:
        return allow
    with open(path) as f:
        for line in f:
            line = line.split("#", 1)[0].strip()
            if line:
                crate, item, *reason = line.split(maxsplit=2)
                allow.append((crate, item))
    return allow


def allowed(allow, crate, path):
    """The entry of `allow` that waives `path` of `crate`, if any."""
    for c, p in allow:
        if c != crate:
            continue
        if p == path or (p.endswith("::*") and (path + "::").startswith(p[:-1])):
            return c, p
    return None


def split_where(sig):
    body, _, where = sig.partition(" where ")
    return body, set(where.split(", ")) if where else set()


# Bounds of OURS a REF bound implies through a blanket impl: rand's
# `impl<R: RngCore> Rng for R` makes every `Rng` an `RngCore`.
IMPLIED_BOUNDS = {"{!RngCore}": "{!Rng}"}


def implied(bound, ref_bounds):
    """Whether `ref_bounds` imply `bound`; `?Sized` only relaxes."""
    ty, _, trait = bound.partition(": ")
    if trait in ("?Sized", "?{!Sized}"):
        return True
    return bound in ref_bounds or f"{ty}: {IMPLIED_BOUNDS.get(trait)}" in ref_bounds


def compatible(ref_sig, our_sig):
    if our_sig.startswith("const fn ") and not ref_sig.startswith("const "):
        our_sig = our_sig[len("const "):]
    if our_sig.endswith(" (provided)") and not ref_sig.endswith(" (provided)"):
        our_sig = our_sig[:-len(" (provided)")]
    ref_body, ref_bounds = split_where(ref_sig)
    our_body, our_bounds = split_where(our_sig)
    pattern = UNNAMEABLE.sub(".+?", re.escape(ref_body))
    pattern = EXTERNAL.sub(lambda m: rf"(?:\{{!{m[1]}\}}|(?:\w+::)*{m[1]})", pattern)
    return re.fullmatch(pattern, our_body) is not None and all(implied(b, ref_bounds) for b in our_bounds)


def flipped(header):
    """`impl From<A> for B` as the `impl Into<B> for A` it provides; `TryFrom` likewise."""
    for source, target in (("TryFrom", "TryInto"), ("From", "Into")):
        head, sep, rest = header.partition(f" {{!{source}}}<")
        if not sep or not head.startswith("impl") or " for " in head:
            continue
        depth = 1
        for i, c in enumerate(rest):
            depth += {"<": 1, ">": -1}.get(c, 0)
            if depth == 0:
                break
        arg, tail = rest[:i], rest[i + 1:]
        if not tail.startswith(" for "):
            return None
        ty, where, bounds = tail[len(" for "):].partition(" where ")
        return f"{head} {{!{target}}}<{ty}> for {arg}{where}{bounds}"
    return None


def through_deref(ours, path):
    """`path`, a method of a type of ours that derefs to one that has it."""
    parent, _, name = path.rpartition("::")
    target = ours.deref.get(parent)
    mine = ours.items.get(f"{target}::{name}")
    if mine is None or mine[0] != "function":
        return None
    kind, sig, deprecated = mine
    return kind, re.sub(rf"(?<![\w:]){re.escape(target)}(?!\w)", parent, sig), deprecated


def compare(ours, ref, allow, used):
    failures, waived, matched = [], [], 0

    def report(path, lines):
        lines = [PRINTED_EXTERNAL.sub(r"\1", line) for line in lines]
        entry = allowed(allow, ref.name, path)
        if entry:
            used.add(entry)
        (waived if entry else failures).append(lines)

    for path, (kind, sig, deprecated) in sorted(ref.items.items()):
        parent = path.rpartition("::")[0]
        deprecated |= parent in ref.items and ref.items[parent][2]
        tag = " [deprecated]" if deprecated else ""
        mine = ours.items.get(path) or through_deref(ours, path)
        if mine is None:
            report(path, [f"missing  {path}  ({kind}){tag}"])
        elif mine[0] != kind or not any(compatible(sig, s) for s in ours.spellings(mine[1])):
            report(path, [f"differs  {path}{tag}",
                          f"    {ref.name}: {kind} {sig}",
                          f"    {ours.name}: {mine[0]} {mine[1]}"])
        else:
            matched += 1
    flips = {f for hs in ours.impls.values() for h in hs if (f := flipped(h))}
    for path, impls in sorted(ref.impls.items()):
        if path not in ref.items:
            continue
        have = ours.impls.get(path, set()) | flips
        spelled = set().union(*map(ours.spellings, have))
        for impl in sorted(impls):
            if not any(compatible(impl, h) for h in spelled):
                trait = impl.split(" for ", 1)[0]
                near = [f"    {ours.name}: {h}" for h in sorted(have) if h.split(" for ", 1)[0] == trait]
                report(path, [f"no impl  {path}: {impl}"] + near)
    return matched, failures, waived


def main(argv):
    allow_file, extra, files = None, False, []
    args = iter(argv)
    for a in args:
        if a == "--allow":
            allow_file = next(args)
        elif a == "--extra":
            extra = True
        else:
            files.append(a)
    if len(files) < 2:
        print(__doc__, file=sys.stderr)
        return 2
    allow = load_allow(allow_file)
    refs = [Crate(f) for f in files[1:]]
    failed, used = False, set()
    for ref in refs:
        ours = Crate(files[0], prefer=frozenset(ref.items))
        matched, failures, waived = compare(ours, ref, allow, used)
        print(f"api-compat: {ref.label}: {len(ref.items)} items, {matched} match, "
              f"{len(failures)} problems, {len(waived)} allowed")
        for lines in failures:
            print("\n".join(lines))
        for lines in waived:
            print("allowed  " + lines[0][9:])
        failed |= bool(failures)
    for crate, path in allow:
        if (crate, path) not in used and crate in {r.name for r in refs}:
            print(f"unused allow  {crate} {path}")
            failed = True
    if extra:
        known = set().union(*(r.items for r in refs))
        for path in sorted(set(ours.items) - known):
            print(f"extra    {path}")
    if not failed:
        print("api-compat: ok")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
