# XLSX 保存保持性：代码级核验（2026-11-29）

Excel 的保存不走 BetterOffice，而是本仓库自己的 Rust 宿主。本文件记录对 `taoffice-excel` 保存路径的代码级核验结论，不是运行时测量：当前环境没有 Rust 工具链（`cargo` 不可用），无法执行插件测试。

## 结论

XLSX 的保存路径在结构上已经满足 §4.2-3：未触碰的 ZIP 条目以原始压缩字节复制，只有授权部件被重新生成；无编辑时直接返回原件字节。

## 机制（附代码位置）

| 行为 | 位置 | 说明 |
| --- | --- | --- |
| 无编辑直接返回原件 | `src-tauri/plugins/taoffice-excel/src/workbook_copy.rs:117-122` | `edits.is_empty()` 时返回 `workbook.bytes().to_vec()`，字节完全相同，满足「无操作保存不写盘」 |
| 未改条目原样复制 | `workbook_copy.rs:179-197` | 逐条 `archive.by_index_raw(index)`，命中 `replacements` 之外的一律 `writer.raw_copy_file(item)`，复制的是压缩字节，成员顺序保持 |
| 只重写命中部件 | `workbook_copy.rs:155-172` | `replacements` 仅包含 `xl/workbook.xml`（calcPr）、被编辑的工作表 XML、公式缓存所在工作表 XML |
| 移除过期计算链 | `workbook_copy.rs:173` + `workbook_copy.rs/calculation_chain.rs:66-97` | 删除 calcChain 部件，并从 `xl/_rels/workbook.xml.rels` 与 `[Content_Types].xml` 中移除对应关系与 Override |
| 字符串不写共享表 | `workbook_copy.rs/sheet.rs:75` | 文本单元格写成 `t="inlineStr"`；插件中没有 `sharedStrings` 引用，编辑不会改写 `xl/sharedStrings.xml` |
| 输出完整性闸门 | `workbook_copy.rs:199-203` | 超过 24 MiB 或仍有未消费的 `replacements`（部件缺失）时直接报错，不产出半成品 |
| 可取消 | `workbook_copy.rs:180,186,204` | 每个条目与阶段都调用 `check_current()`，便于租约撤销与超时 |

## 已有测试

`src-tauri/plugins/taoffice-excel/src/workbook_copy/tests.rs:29` 的
`replaces_only_targeted_cells_and_preserves_every_other_package_part` 已断言：
`source.len() == copy.len()`，且除 `xl/workbook.xml` 与 `xl/worksheets/sheet1.xml` 外，
每个条目的未压缩字节与原件完全相等。这就是本设计要的性质，且已经在主干上。

## 与设计 §4.2.1 的差异

§4.2.1 的 Excel 行只授权了工作表 XML 与 `xl/styles.xml` 的数字格式追加，缺少以下**实现中必然发生**的派生变动，需要补进授权表：

1. `xl/workbook.xml` 的 `calcPr` 追加 `fullCalcOnLoad="1" forceFullCalc="1"`（有编辑时总是发生）。
2. `xl/calcChain.xml` 的删除，以及 `xl/_rels/workbook.xml.rels` 与 `[Content_Types].xml` 的对应条目清理（依赖过期时发生）。
3. 公式缓存所在工作表 XML 的 `<v>` 重写（跨表依赖时发生）。

不补这三条，模块自己的保存会被自己的校验判为「表外变动」。

## 覆盖缺口

| 缺口 | 建议 |
| --- | --- |
| 现有测试只覆盖「改两个单元格」一条路径 | 增加 calcChain 删除、跨表公式缓存、无编辑返回原件、超限拒绝四类用例 |
| 没有断言压缩字节（只断言未压缩字节） | 目前 `raw_copy_file` 已复制压缩字节，可加一条按 local header 比较的断言以防回归 |
| 未覆盖 128 单元格上限之外的分批提交 | 与 `workbook/apply` 的版本化批次一起设计后再补 |
