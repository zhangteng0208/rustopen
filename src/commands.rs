//! 可搜索命令目录：菜单、命令面板与快捷键说明共享同一份动作名称与按键。
//! 这里只描述动作；实际执行仍由界面层负责，避免纯 UI 动作混进核心逻辑。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub shortcut: &'static str,
    pub category: &'static str,
    pub keywords: &'static str,
}

/// 顺序即命令面板中的默认推荐顺序：高频文件操作在前。
pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec { id: "file.new", label: "新建空白页", shortcut: "Ctrl+N", category: "文件", keywords: "new tab 新建" },
    CommandSpec { id: "file.open", label: "打开文件…", shortcut: "Ctrl+O", category: "文件", keywords: "open file 打开" },
    CommandSpec { id: "file.open_folder", label: "打开文件夹…", shortcut: "", category: "文件", keywords: "folder workspace 目录 工作区" },
    CommandSpec { id: "file.compare", label: "比较文件…", shortcut: "Ctrl+Alt+D", category: "文件", keywords: "compare diff 对比 比较 差异 快照 只读" },
    CommandSpec { id: "file.save", label: "保存", shortcut: "Ctrl+S", category: "文件", keywords: "save 写入" },
    CommandSpec { id: "file.save_as", label: "另存为…", shortcut: "Ctrl+Shift+S", category: "文件", keywords: "save as 导出" },
    CommandSpec { id: "file.close_tab", label: "关闭当前标签", shortcut: "Ctrl+W", category: "文件", keywords: "close tab 关闭" },
    CommandSpec { id: "file.reload", label: "重新载入磁盘内容", shortcut: "Ctrl+R", category: "文件", keywords: "reload 刷新 还原" },
    CommandSpec { id: "file.quick_open", label: "快速打开文件…", shortcut: "Ctrl+P", category: "导航", keywords: "quick open file search 最近 文件 搜索" },
    CommandSpec { id: "goto.line", label: "转到行:列…", shortcut: "Ctrl+G", category: "导航", keywords: "goto line column 行列 跳转" },
    CommandSpec { id: "view.outline_list", label: "搜索当前文件大纲…", shortcut: "Ctrl+Shift+O", category: "导航", keywords: "outline symbols 大纲 符号 跳转" },
    CommandSpec { id: "edit.find", label: "查找", shortcut: "Ctrl+F", category: "编辑", keywords: "find search 搜索 查找" },
    CommandSpec { id: "edit.replace", label: "查找并替换", shortcut: "Ctrl+H", category: "编辑", keywords: "replace 搜索 替换" },
    CommandSpec { id: "edit.format", label: "格式化 JSON / JSONC", shortcut: "Shift+Alt+F", category: "编辑", keywords: "format json 美化 格式化" },
    CommandSpec { id: "view.outline", label: "切换大纲", shortcut: "Ctrl+B", category: "视图", keywords: "outline symbols 符号 结构" },
    CommandSpec { id: "view.preview", label: "切换 Markdown 预览", shortcut: "Ctrl+Shift+V", category: "视图", keywords: "preview markdown 预览" },
    CommandSpec { id: "view.next_tab", label: "切换到下一个标签", shortcut: "Ctrl+Tab", category: "视图", keywords: "next tab 标签 下一个" },
    CommandSpec { id: "view.prev_tab", label: "切换到上一个标签", shortcut: "Ctrl+Shift+Tab", category: "视图", keywords: "previous tab 标签 上一个" },
    CommandSpec { id: "view.back_tab", label: "返回上一个访问的标签", shortcut: "Alt+Left", category: "视图", keywords: "back history tab 返回 历史" },
    CommandSpec { id: "view.settings", label: "打开设置", shortcut: "Ctrl+,", category: "视图", keywords: "settings preferences 偏好 设置" },
    CommandSpec { id: "view.activity", label: "查看本次操作记录", shortcut: "", category: "视图", keywords: "activity history log feedback 历史 记录 反馈 状态" },
    CommandSpec { id: "app.quit", label: "退出 RustOpen", shortcut: "Ctrl+Q", category: "应用", keywords: "quit exit 关闭 退出" },
];

/// 返回原始索引；稳定排序让同等匹配保持目录顺序。输入可含空格，必须全部命中。
pub fn filter_commands(query: &str) -> Vec<usize> {
    let terms: Vec<String> = query.split_whitespace().map(|s| s.to_lowercase()).collect();
    if terms.is_empty() {
        return (0..COMMANDS.len()).collect();
    }
    let mut ranked: Vec<(u16, usize)> = COMMANDS
        .iter()
        .enumerate()
        .filter_map(|(index, command)| {
            let label = command.label.to_lowercase();
            let haystack = format!("{} {} {} {}", label, command.category, command.keywords, command.shortcut).to_lowercase();
            if !terms.iter().all(|term| haystack.contains(term)) {
                return None;
            }
            let rank = if terms.iter().all(|term| label.contains(term)) { 0 } else if terms.iter().all(|term| haystack.contains(term)) { 1 } else { 2 };
            Some((rank, index))
        })
        .collect();
    ranked.sort_by_key(|(rank, index)| (*rank, *index));
    ranked.into_iter().map(|(_, index)| index).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_id_is_unique_and_searchable() {
        let mut ids: Vec<_> = COMMANDS.iter().map(|command| command.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), COMMANDS.len());
        for command in COMMANDS {
            assert!(filter_commands(command.label).iter().any(|index| COMMANDS[*index].id == command.id), "{}", command.id);
            assert!(!command.category.is_empty());
        }
    }

    #[test]
    fn multi_term_filter_narrows_and_irrelevant_query_is_empty() {
        assert_eq!(filter_commands("").len(), COMMANDS.len());
        let save = filter_commands("另存 ctrl");
        assert_eq!(save.first().map(|index| COMMANDS[*index].id), Some("file.save_as"));
        assert!(filter_commands("definitely-no-such-command").is_empty());
    }

}
