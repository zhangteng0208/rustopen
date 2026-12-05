"""RustOpen 演示：Python 缩进折叠 + 类型高亮示例"""

import json
from dataclasses import dataclass, field
from pathlib import Path


@dataclass
class Doc:
    path: Path
    lang: str = "plain"
    dirty: bool = False
    tags: list[str] = field(default_factory=list)

    def mark_dirty(self) -> None:
        """把文档标记为已修改"""
        self.dirty = True

    def read(self) -> str:
        try:
            return self.path.read_text(encoding="utf-8")
        except OSError as exc:
            print(f"读取失败: {exc}")
            return ""


def scan(folder: Path) -> list[Doc]:
    docs: list[Doc] = []
    for p in sorted(folder.iterdir()):
        if p.is_file() and p.suffix in {".rs", ".json", ".md", ".toml"}:
            docs.append(Doc(path=p, lang=p.suffix.lstrip(".")))
    return docs


if __name__ == "__main__":
    folder = Path("samples")
    for d in scan(folder):
        print(f"{d.lang:>6}  {d.path.name}")
    print(json.dumps({"count": len(scan(folder))}, ensure_ascii=False))