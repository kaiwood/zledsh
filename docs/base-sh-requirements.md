# Issue 8 base shell requirement ledger

The first 594 rows carry forward the granular checks in the earlier shell audit, including its test names and historical findings. The clause link on each section identifies the source; cross-check the text and references against the current Issue 8 page before closing the row. Use the [target matrix and disposition rules](base-sh-evidence.md#release-matrix) for sign-off. This is a release checklist, not a claim that every relevant clause has already been independently accounted for.

An unchecked row can have historical evidence but still need a release disposition. A historical “Pass” is not a current release pass. Close a row only when it has an explicit required/optional/unspecified determination and evidence on the targets where it applies. Keep any missing evidence, confirmed mismatch, or target skip explicit. Matrix additions and newer results are [recorded alongside the ledger](base-sh-evidence.md). Host utility and optional profile qualification are separate; references to those features here do not establish support.

## Recheck A — `f876778`

Locked serial Cargo suites with `--nocapture`: macOS 26.5.1 arm64 reported 564 passed and two ignored; Debian 12.14 arm64 reported 571 passed and two ignored, plus three additional focused unprivileged permission passes. The Debian run generated Czech UTF-8 in addition to the image’s UTF-8, ISO-8859-1 and Shift-JIS locales. The five macOS native pathname early returns remain excluded from the verified behavior; see [target exceptions](base-sh-evidence.md#native-pathname-dispositions). The checked rows below describe only the named cases, not the whole surrounding clause.

## Recheck B — `edd7731`

Locked serial Cargo suites with `--nocapture`: macOS arm64 reported 564 passes and two ignored; Debian arm64 reported 571 passes and two ignored, plus three unprivileged permission rechecks. Czech UTF-8 was installed in the Debian container. The same five macOS pathname fixtures returned early; those cases remain [target-limited](base-sh-evidence.md#native-pathname-dispositions). The reviewed checks and merely rerun references are distinguished below. A passing fixture supports only its asserted outcomes; **named fixtures passed** is not a sign-off for the whole row.

## [§2.1 — Interpretation](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_01)

- [x] **SH-001.** Read file, `-c`, and stdin input through the native parser. **Verified (A).** Recheck: `isolated_sh_entry_runs_portable_code_in_each_input_mode`.
- [ ] **SH-002.** Apply tokenization, parsing, expansion, redirection, execution, and status collection in the specified order.
- [x] **SH-003.** Treat a leading `#!` in shell input as unspecified, not as a portable grammar extension. **Unspecified (Issue 8).**
- [ ] **SH-004.** Audit alias and complete-command boundaries separately from the high-level execution sequence.

## [§2.2 — Quoting](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_02)

- [ ] **SH-005.** Protect each character that must be quoted to represent itself. Evidence: `quote_contexts_keep_literal_characters_and_nested_expansions`, `quote_removal_preserves_literal_and_expansion_produced_quotes`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-006.** Test characters that need quoting only in certain syntactic contexts. Evidence: `token_boundaries_distinguish_comments_blanks_operators_and_eof`, `only_unquoted_metacharacters_are_active`, `tilde_expands_only_in_eligible_unquoted_positions`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-007.** Preserve the next character after an unquoted backslash.
- [ ] **SH-008.** Preserve every character within single quotes; a literal single quote cannot occur inside them.
- [ ] **SH-009.** Preserve ordinary characters within double quotes.
- [ ] **SH-010.** Test `$`, backquote, backslash, and closing double quote in their distinct contexts.
- [ ] **SH-011.** Apply the restricted double-quoted backslash escape set.
- [ ] **SH-012.** Find the closing `)` of `$(...)` without treating its nested input as double-quoted.
- [ ] **SH-013.** Match `${...}` delimiters within double quotes, including nested expansions and escaped braces.
- [ ] **SH-014.** Distinguish quoting within the four substring-removal forms from quoting in other parameter forms.
- [ ] **SH-015.** Distinguish dollar-single quotes from literal `$'` inside double quotes.
- [ ] **SH-016.** Check the dollar-single-quote backslash escape.
- [ ] **SH-017.** Check the dollar-single-quote single-quote escape.
- [ ] **SH-018.** Check the dollar-single-quote double-quote escape.
- [ ] **SH-019.** Check the dollar-single-quote alert escape.
- [ ] **SH-020.** Check the dollar-single-quote backspace escape.
- [ ] **SH-021.** Check the dollar-single-quote escape-character escape.
- [ ] **SH-022.** Check the dollar-single-quote form-feed escape.
- [ ] **SH-023.** Check the dollar-single-quote newline escape.
- [ ] **SH-024.** Check the dollar-single-quote carriage-return escape.
- [ ] **SH-025.** Check the dollar-single-quote tab escape.
- [ ] **SH-026.** Check the dollar-single-quote vertical-tab escape.
- [ ] **SH-027.** Check the dollar-single-quote control-character (`\cX`) escape.
- [ ] **SH-028.** Check the dollar-single-quote hexadecimal escape.
- [ ] **SH-029.** Check the dollar-single-quote octal escape.
- [ ] **SH-030.** Stop a numeric quote escape at its specified boundary.
- [ ] **SH-031.** Preserve high bytes from numeric quote escapes without requiring UTF-8.
- [ ] **SH-032.** Document the choice for zero-byte escapes.
- [ ] **SH-033.** Document unspecified escape cases and locale-unrepresentable named escapes. Evidence: `docs/shell-bytes.md` documents unrecognized and out-of-range escapes and the locale policy for named controls. Locale validation was subsequently implemented in `5611e69`; an unrepresentable named control now fails instead of emitting invalid bytes.
- [ ] **SH-034.** Decode dollar-single-quote escapes at the specified phase; an escaped apostrophe must not close the quote.
- [ ] **SH-035.** Remove an unquoted backslash-newline before tokenization without inserting a separator. Logical lookahead matches joined characters without consuming a failed probe; raw reads preserve quoted text, comments and here-document data. Verified nested parameter, command and arithmetic substitutions in command-string, file and stdin modes, legacy backquote quote contexts, and EOF after a continuation in batch and forced-interactive input (`5611e69`).
- [ ] **SH-036.** Validate named dollar-single-quote controls against the active locale. `\e` and `\cX` use the locale's character encoding; an unrepresentable control is an error. Numeric escapes stay byte-valued. Verified named control output and a quoted here-document delimiter with real locale conversion; a deterministic unit test exercises rejection since the host fixtures represent the named controls (`5611e69`).

## [§2.3 — Token recognition and aliases](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_03)

- [ ] **SH-037.** Keep quoting, substitution, and nested syntax intact in the original token. Evidence: `quote_contexts_keep_literal_characters_and_nested_expansions`, `backquoted_substitution_preserves_status_quoting_and_nested_documents`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-038.** Treat a newline as its own token when appropriate. Evidence: `token_boundaries_distinguish_comments_blanks_operators_and_eof`. **Verified for the named cases (B).**
- [x] **SH-039.** Discard blank delimiters without emitting an empty token. Evidence: `token_boundaries_distinguish_comments_blanks_operators_and_eof`. **Verified for the named cases (B).**
- [x] **SH-040.** Skip a `#` comment only where token recognition allows it, retaining its newline. Evidence: `token_boundaries_distinguish_comments_blanks_operators_and_eof`. **Verified for the named cases (B).**
- [x] **SH-041.** Finish a word on an unquoted operator and reprocess the operator character. Evidence: `token_boundaries_distinguish_comments_blanks_operators_and_eof`, `simple_words_and_redirect_productions`. **Verified for the named cases (B).**
- [x] **SH-042.** Accept the final token before end-of-input. Evidence: `token_boundaries_distinguish_comments_blanks_operators_and_eof`. **Verified for the named cases (B).**
- [x] **SH-043.** Switch between ordinary tokens and here-document bodies at the prescribed newline. Evidence: `continued_here_delimiters_keep_their_quoting_mode`, `nested_substitution_reads_its_own_here_documents`. **Verified for the named cases (B).**
- [x] **SH-044.** Queue multiple here-documents in source order. Evidence: `here_document_bodies_are_read_in_order_but_only_expanded_if_executed`. **Verified (A).**
- [x] **SH-045.** Preserve pending tokens while collecting here-documents. Evidence: `here_document_bodies_are_read_in_order_but_only_expanded_if_executed`, `aliases_inside_substitutions_respect_here_document_bodies`. **Verified (A).**
- [x] **SH-046.** Execute complete commands at the permitted boundaries rather than assuming whole-file parsing. Evidence: `programs_lists_and_pipelines`, `aliases_supply_shell_tokens_and_see_the_complete_command_boundary`. **Verified for the named cases (B).**
- [x] **SH-047.** Expand only eligible unquoted alias names. Evidence: `alias_lookup_respects_quotes_reserved_words_and_recursive_frames`. **Verified for the named cases (B).**
- [x] **SH-048.** Recognize aliases in command-name positions subject to reserved-word precedence. Evidence: `alias_lookup_respects_quotes_reserved_words_and_recursive_frames`. **Verified for the named cases (B).**
- [x] **SH-049.** Prevent direct and indirect recursive alias replacement. Evidence: `alias_lookup_respects_quotes_reserved_words_and_recursive_frames`. **Verified for the named cases (B).**
- [x] **SH-050.** Reprocess alias replacement text as input, including operators and quoting. Evidence: `aliases_supply_shell_tokens_and_see_the_complete_command_boundary`. **Verified for the named cases (B).**
- [x] **SH-051.** Use a trailing blank in an alias value to determine eligibility of the following token. Evidence: `continued_reserved_words_and_alias_names_use_logical_tokens`, `aliases_preserve_heredoc_bodies_and_stop_recursive_replacements`. **Verified (A).**
- [x] **SH-052.** Check alias changes across complete commands, compound commands, and substitutions. Evidence: `aliases_supply_shell_tokens_and_see_the_complete_command_boundary`, `continued_reserved_words_and_alias_names_use_logical_tokens`, `aliases_inside_substitutions_respect_here_document_bodies`. **Verified (A).**
- [ ] **SH-053.** Document the unspecified alias cases rather than using host-shell behavior as the contract. Audit: Pass (documentation): README records complete-command activation and rejects alias-provided substitution delimiters; the replacement frame in syntax.rs adds a synthetic separator (Issue 8 permits it).
- [ ] **SH-054.** Recognize operators by the continuation and termination rules. Verified on macOS arm64: continued AND-OR operators in command, file and stdin input; continued redirection and case operators; and single operators, quoting and blanks at logical-character boundaries. See `operator_lookahead_uses_logical_adjacency` and `operators_do_not_join_across_blanks_or_accept_invalid_neighbors` (`0b9a5de`).

## [§2.4 — Reserved words](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_04)

- [x] **SH-055.** Recognize each required reserved word only at a grammar-permitted position and only when unquoted. Evidence: `grammar_recognizes_unquoted_reserved_words_only_in_keyword_positions`, `opening_parentheses_delimit_reserved_words_without_blanks`, and `for_and_case_classify_reserved_tokens_by_grammar_position` cover the keyword spellings, quotation, and contextual name, wordlist, subject, and case-pattern positions. macOS arm64 (`a7a02b5`). **Verified for the named cases (B).**
- [x] **SH-056.** Recognize `in`, `do`, and `esac` in their special grammar contexts. Evidence: `compounds_and_case_alternatives`, `for_headers_accept_inline_do_and_linebreak_before_in`. **Verified for the named cases (B).**
- [x] **SH-057.** Do not require an extension spelling where the standard leaves behavior unspecified. Audit: Pass (scope): §2.4 permits additional reserved words without requiring them; [[, ]] and arithmetic commands are documented extensions, not core gates. **Optional scope (Issue 8).**

## [§2.5 — Parameters and variables](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_05)

- [x] **SH-058.** Distinguish set-empty from unset and preserve arbitrary non-NUL scalar bytes. Evidence: `nested_parameter_defaults_distinguish_unset_and_empty`, `scalar_assignments_and_exports_preserve_native_values`. **Verified (A).**
- [ ] **SH-059.** Initialize positional parameters at shell and function entry. Evidence: `named_script_preserves_arguments_and_separates_commands_from_stdin`, `functions_restore_locals_and_arguments`, `multidigit_positional_parameters_require_braces`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-060.** Preserve positional parameters through each supported assignment mechanism and restore the caller frame after a function. Evidence: `functions_restore_locals_and_arguments`, `set_replaces_and_clears_positionals_without_changing_the_shell_name`, `shift_uses_default_zero_and_explicit_counts_without_changing_zero`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-061.** Require braces for multi-digit positional parameters. Evidence: `multidigit_positional_parameters_require_braces`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-062.** Check quoted `$@` field boundaries, zero arguments, and concatenation. Evidence: `quoted_at_preserves_boundaries_and_unquoted_at_splits_each_parameter`, `zero_parameters_do_not_create_at_fields_or_remove_adjacent_text_or_quotes`. **Verified for the named cases (B).**
- [ ] **SH-063.** Check unquoted `$@` with and without field splitting. Evidence: `quoted_at_preserves_boundaries_and_unquoted_at_splits_each_parameter`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-064.** Check quoted and unquoted `$*`, first `IFS` character, unset `IFS`, and empty `IFS`. Evidence: `star_joins_without_splitting_but_preserves_initial_fields_when_unquoted`, `quoted_star_uses_the_first_native_ifs_character`. **Verified for the named cases (B).**
- [x] **SH-065.** Check `$#` independently of the contents of arguments. Evidence: `multidigit_positional_parameters_require_braces`. **Verified for the named cases (B).**
- [x] **SH-066.** Check `$?` after a command, pipeline, asynchronous list, and trap. Evidence: `last_status_reports_initial_pipeline_async_and_trap_results`, `exit_without_operands_in_an_exit_trap_uses_the_pretrap_status`. **Verified for the named cases (B).**
- [x] **SH-067.** Check `$-` against enabled single-letter options. Evidence: `option_parameter_reflects_interactive_invocation_and_is_inherited`. **Verified for the named cases (B).**
- [x] **SH-068.** Keep `$$` tied to the invoked shell, including subshell environments. Evidence: `shell_pid_is_stable_in_subshells_substitutions_and_pipeline_stages`. **Verified for the named cases (B).**
- [x] **SH-069.** Check `$0` in each invocation mode and within functions. Evidence: `command_status_streams_arguments_and_side_effects`, `s_flag_reads_commands_from_stdin_and_treats_operands_as_arguments`, `named_script_preserves_arguments_and_separates_commands_from_stdin`, `functions_accept_compound_bodies_and_defer_their_redirections`. **Verified for the named cases (B).**
- [x] **SH-070.** Import valid environment variable names and retain export attributes. Evidence: `inherited_exported_values_are_updated_but_invalid_names_are_not_shell_names`. **Verified for the named cases (B).**
- [x] **SH-071.** Audit invalid environment names and implementation latitude at the child boundary. Evidence: `inherited_exported_values_are_updated_but_invalid_names_are_not_shell_names`. **Verified for the named cases (B).**
- [ ] **SH-072.** Check startup initialization of `IFS` and its default versus explicitly empty behavior. Evidence: `default_and_unset_ifs_split_only_unquoted_expansions`, `null_ifs_still_drops_implicit_empty_fields_but_not_quoted_ones`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-073.** Check `LANG` and nonempty `LC_ALL` priority. Evidence: `field_splitting_selects_lc_all_then_ctype_then_lang`. **Verified for the named cases (B).**
- [ ] **SH-074.** Check `LC_COLLATE` in patterns, pathname ordering, and variable listings. Evidence: `pathname_order_follows_collation_category`, `set_listing_orders_names_by_lc_collate`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-075.** Check empty and relative entries in `PATH` and default behavior when unset. Evidence: `path_entries_use_current_relative_and_default_lookup`. **Verified for the named cases (B).**
- [x] **SH-076.** Check `PPID` and the value seen in subshells. Evidence: `parent_pid_is_initialized_and_inherited_by_subshells`. **Verified for the named cases (B).**
- [x] **SH-077.** Check validation and initialization of inherited `PWD` and its updates via `cd`. Evidence: `pwd_is_initialized_from_only_valid_inherited_paths`, `cd_and_pwd_distinguish_logical_and_physical_directories`. **Verified for the named cases (B).**
- [ ] **SH-078.** Check `$!` before and after asynchronous execution and across job transitions. The braced-status regression checks unset and newly launched forms. In a macOS PTY, `last_background_pid_tracks_bg_but_not_fg` independently records the stopped pipeline’s last PID, verifies the `bg` update and `wait` status, and confirms that `fg` leaves `$!` unchanged (`46287e0`). Retention limits remain a separate entry.
- [ ] **SH-079.** Check `HOME` for all shell consumers without assuming a login database value. The macOS forced-interactive regression verifies that rc lookup uses launch `HOME`, while `cd`, bare tilde and `%~` use the live value. `cd`, tilde and launch rc lookup use native paths; `%~` is text-based. The README documents the distinction and the explicit `~login` lookup (`775a228`).
- [ ] **SH-080.** Check `LC_CTYPE` character interpretation and distinction between startup lexical processing and later expansion. The startup locale controls character boundaries and unquoted blanks; the live locale controls character-based expansions. Verified UTF-8, ISO-8859-1, multibyte Shift-JIS (including an ASCII-looking trail byte), subshells, a fresh `exec` shell, and canonical native terminal input (`25950c8`, `4e0b570`). macOS and glibc classify some blanks differently; fixtures use the actual host class. C/POSIX UTF-8 compatibility and the UTF-8-only rich editor are documented.
- [ ] **SH-081.** Check `LC_MESSAGES` for diagnostics. Verified French and English selection and live `LC_ALL`/`LC_MESSAGES`/`LANG` precedence for parameter, syntax, redirection and command execution errors, including child execution errors. Script-supplied text is unchanged; English detail is the fallback for strings without a translation (`25950c8`). XSI catalogs remain separate.

## [§2.6 — Word expansion](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_06)

- [x] **SH-082.** Apply the initial expansions in textual order, then field splitting, pathname expansion, and quote removal. Evidence: `mixed_word_expands_left_to_right_before_splitting_and_globbing` combines an arithmetic assignment, command substitution, parameter assignment, field splitting, pathname expansion, and a quoted wildcard. macOS arm64 (`3377c7e`). **Verified for the named cases (B).**
- [x] **SH-083.** Retain explicit quoted empty fields and omit implicit empty fields where required. Evidence: `null_ifs_still_drops_implicit_empty_fields_but_not_quoted_ones`, `continued_parameter_expansion_names_and_operators_are_joined`. **Verified for the named cases (B).**
- [ ] **SH-084.** Restrict creation of multiple fields to the operations allowed by the standard. Evidence: `nested_defaults_preserve_only_eligible_field_boundaries` supplements the existing positional, splitting, globbing, and lexical brace fixtures; §2.6 permits the documented opt-in brace expansion. macOS arm64 (`30657fe`). **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-085.** Expand an eligible unquoted tilde, including eligible positions after `=` and `:` in assignments. Evidence: `tilde_expands_only_in_eligible_unquoted_positions`, `continued_tilde_prefixes_remain_eligible`. **Verified for the named cases (B).**
- [x] **SH-086.** Resolve bare tilde from `HOME`; resolve login prefixes via the account database. Evidence: `tilde_expands_only_in_eligible_unquoted_positions`, `named_tilde_looks_up_home_independently_of_shell_home`. **Verified for the named cases (B).**
- [x] **SH-087.** Protect the tilde result from splitting and pathname expansion. Evidence: `tilde_preserves_native_home_bytes_and_explicit_empty_fields`, `tilde_expands_only_in_eligible_unquoted_positions`. **Verified (A).**
- [x] **SH-088.** Handle empty versus unset `HOME`, unknown login names, and empty expansion at the start of the word as specified. Evidence: `tilde_preserves_native_home_bytes_and_explicit_empty_fields`, `tilde_expands_only_in_eligible_unquoted_positions`. **Verified for the named cases (B).**
- [x] **SH-089.** Recognize the longest valid unbraced parameter name. Evidence: `unbraced_expansion_consumes_the_longest_name_even_when_unset`. **Verified for the named cases (B).**
- [x] **SH-090.** Find the matching parameter-expansion brace through nested syntax. Evidence: `quote_contexts_keep_literal_characters_and_nested_expansions`, `continued_parameter_expansion_names_and_operators_are_joined`. **Verified (A).**
- [x] **SH-091.** Test `${p-word}` versus `${p:-word}` for unset, null, and non-null parameters. Evidence: `parameter_modifier_matrix_distinguishes_unset_empty_and_nonempty`. **Verified for the named cases (B).**
- [x] **SH-092.** Test `${p=word}` versus `${p:=word}` and assignment side effects. Evidence: `parameter_modifier_matrix_distinguishes_unset_empty_and_nonempty`, `parameter_length_assignment_and_quoted_operator_words`. **Verified for the named cases (B).**
- [x] **SH-093.** Test `${p?word}` versus `${p:?word}`, stderr, and interactive versus noninteractive consequences. Evidence: `parameter_question_errors_allow_only_the_interactive_shell_to_continue`, `parameter_error_terminates_noninteractive_execution`. **Verified for the named cases (B).**
- [x] **SH-094.** Test `${p+word}` versus `${p:+word}` and when `word` is skipped. Evidence: `parameter_modifier_matrix_distinguishes_unset_empty_and_nonempty`. **Verified for the named cases (B).**
- [x] **SH-095.** Expand the operand of each operator only when needed. Evidence: `parameter_modifier_matrix_distinguishes_unset_empty_and_nonempty`, `parameter_length_assignment_and_quoted_operator_words`, `parameter_error_terminates_noninteractive_execution`. **Verified for the named cases (B).**
- [x] **SH-096.** Check quoting of nested operand words and empty alternate words. Evidence: `parameter_length_assignment_and_quoted_operator_words`, `parameter_modifier_matrix_distinguishes_unset_empty_and_nonempty`. **Verified for the named cases (B).**
- [ ] **SH-097.** Count characters for `${#p}` in each applicable locale. Evidence: `parameter_length_uses_the_selected_character_locale`, `length_expansion_accepts_the_positional_count_symbol`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-098.** Test shortest prefix removal `${p#pat}`. Evidence: `parameter_trimming_uses_shortest_or_longest_text_match`. **Verified for the named cases (B).**
- [x] **SH-099.** Test longest prefix removal `${p##pat}`. Evidence: `parameter_trimming_uses_shortest_or_longest_text_match`. **Verified for the named cases (B).**
- [x] **SH-100.** Test shortest suffix removal `${p%pat}`. Evidence: `parameter_trimming_uses_shortest_or_longest_text_match`. **Verified for the named cases (B).**
- [x] **SH-101.** Test longest suffix removal `${p%%pat}`. Evidence: `parameter_trimming_uses_shortest_or_longest_text_match`. **Verified for the named cases (B).**
- [x] **SH-102.** Distinguish quoting the pattern from quoting the containing expansion and handle nonmatches. Evidence: `parameter_trimming_uses_shortest_or_longest_text_match`, `quote_contexts_keep_literal_characters_and_nested_expansions`. **Verified for the named cases (B).**
- [x] **SH-103.** Execute `$(...)` in the specified subshell environment and parse nested syntax. Evidence: `command_substitution_removes_only_trailing_newlines_and_keeps_data_literal`, `nested_substitution_reads_its_own_here_documents`, `shell_pid_is_stable_in_subshells_substitutions_and_pipeline_stages`. **Verified (A).**
- [x] **SH-104.** Execute legacy backquoted substitution with its distinct escape and nesting rules. Evidence: `backquoted_substitution_preserves_status_quoting_and_nested_documents`. **Verified (A).**
- [x] **SH-105.** Remove trailing newlines without deleting embedded newlines. Evidence: `command_substitution_removes_only_trailing_newlines_and_keeps_data_literal`. **Verified for the named cases (B).**
- [x] **SH-106.** Keep substitution output out of a second round of shell parsing; split or glob only as permitted. Evidence: `command_substitution_removes_only_trailing_newlines_and_keeps_data_literal`, `default_and_unset_ifs_split_only_unquoted_expansions`. **Verified for the named cases (B).**
- [ ] **SH-107.** Document behavior for NUL output and the `$((` arithmetic-versus-command ambiguity. Audit: Pass (documentation): see shell-bytes.md for NUL rejection and the arithmetic-first interpretation of adjacent opening parentheses.
- [ ] **SH-108.** Check arithmetic expansion precedence and grouping required by the referenced C rules. Evidence: `arithmetic_expands_operands_and_short_circuits_without_side_effects`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-109.** Support required integer width and constant forms. Evidence: `raw_arithmetic_constants_cover_signed_long_width`. **Verified for the named cases (B).**
- [ ] **SH-110.** Expand arithmetic operands in the stated quote context. Evidence: `arithmetic_expands_operands_and_short_circuits_without_side_effects`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-111.** Apply required assignments, variable lookup, and status on invalid arithmetic. Evidence: `arithmetic_expands_operands_and_short_circuits_without_side_effects`, `arithmetic_reports_invalid_variables_and_division`. **Verified for the named cases (B).**
- [ ] **SH-112.** Separate required arithmetic syntax from optional arithmetic forms. Audit: Pass (scope): §2.6.4 requires signed long and C integer constants; standalone arithmetic commands are documented extensions. Required constant widths are checked by raw_arithmetic_constants_cover_signed_long_width.
- [x] **SH-113.** Split only eligible bytes produced by expansion. Evidence: `default_and_unset_ifs_split_only_unquoted_expansions`, `assignments_redirection_operands_and_here_documents_do_not_split`. **Verified for the named cases (B).**
- [x] **SH-114.** Use the default delimiter characters when `IFS` is unset. Evidence: `default_and_unset_ifs_split_only_unquoted_expansions`. **Verified for the named cases (B).**
- [x] **SH-115.** Do not split if `IFS` is set empty. Evidence: `null_ifs_still_drops_implicit_empty_fields_but_not_quoted_ones`. **Verified for the named cases (B).**
- [x] **SH-116.** Distinguish IFS whitespace from other IFS delimiters. Evidence: `custom_ifs_distinguishes_whitespace_and_non_whitespace_terminators`. **Verified for the named cases (B).**
- [x] **SH-117.** Decode complete locale characters in `IFS` as delimiter byte sequences. Evidence: `field_splitting_uses_native_latin1_ifs`, `field_splitting_matches_utf8_ifs_only_within_each_expansion`. **Verified (A).**
- [x] **SH-118.** Process arbitrary input bytes without lossy decoding. Evidence: `field_splitting_preserves_non_delimiter_bytes`. **Verified for the named cases (B).**
- [x] **SH-119.** Match delimiters at the specified expansion boundaries. Evidence: `field_splitting_matches_utf8_ifs_only_within_each_expansion`. **Verified for the named cases (B).**
- [x] **SH-120.** Discard leading/trailing IFS whitespace and group adjacent delimiter whitespace. Evidence: `default_and_unset_ifs_split_only_unquoted_expansions`, `custom_ifs_distinguishes_whitespace_and_non_whitespace_terminators`. **Verified for the named cases (B).**
- [x] **SH-121.** Emit empty fields at the specified non-whitespace delimiters. Evidence: `custom_ifs_distinguishes_whitespace_and_non_whitespace_terminators`, `field_splitting_matches_utf8_ifs_only_within_each_expansion`. **Verified for the named cases (B).**
- [x] **SH-122.** Do not create an extra field after a final terminator. Evidence: `field_splitting_matches_utf8_ifs_only_within_each_expansion`. **Verified for the named cases (B).**
- [x] **SH-123.** Apply pathname expansion after field splitting unless `-f` is set. Evidence: `globbing_follows_splitting_but_never_resplits_or_reglobs_the_matches`, `noglob_preserves_field_splitting_and_does_not_disable_case_patterns`. **Verified for the named cases (B).**
- [x] **SH-124.** Remove syntactic quotes last without removing quote bytes produced as data. Evidence: `quote_removal_preserves_literal_and_expansion_produced_quotes`. **Verified for the named cases (B).**
- [x] **SH-125.** Retain quote provenance where a subsequent pattern consumer needs it. Evidence: `case_subject_is_not_split_and_pattern_quotes_remain_significant`, `only_unquoted_metacharacters_are_active`. **Verified for the named cases (B).**

## [§2.7 — Redirection](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_07)

- [x] **SH-126.** Parse descriptor prefixes only when adjacent and unquoted. Evidence: `quoted_and_spaced_numbers_are_arguments_not_redirect_prefixes`, `continued_assignment_and_io_number_keep_their_token_classes`. **Verified (A).**
- [ ] **SH-127.** Audit the required descriptor range and implementation-defined extensions. Evidence: `input_accepts_long_lines_but_reports_descriptor_and_nesting_limits`, `foreground_child_inherits_descriptor_nine`.
- [ ] **SH-128.** Expand operands by redirection type and distinguish interactive pathname expansion from noninteractive behavior. Audit: Pass (policy): expand_bytes supplies ordinary redirect operands without splitting or globbing; here-input has its own path. README documents opting out of permitted interactive globbing; assignments_redirection_operands_and_here_documents_do_not_split and redirects_use_native_path_bytes cover the noninteractive behavior.
- [x] **SH-129.** Apply redirects left to right and preserve side effects of earlier successful redirects. Evidence: `redirections_are_resolved_left_to_right_and_do_not_leak`, `command_exec_keeps_only_successful_redirections_on_failure`. **Verified (A).**
- [x] **SH-130.** Set default descriptors separately for input and output operators. Evidence: `default_redirects_create_truncate_and_close_the_expected_descriptors`. **Verified (A).**
- [x] **SH-131.** Open `<` for input and report open failures. Evidence: `input_redirect_is_local_to_the_command_and_works_for_builtins_and_children`, `failed_input_redirect_skips_the_command_and_leaves_input_intact`. **Verified (A).**
- [x] **SH-132.** Create or truncate with `>` as appropriate. Evidence: `default_redirects_create_truncate_and_close_the_expected_descriptors`. **Verified (A).**
- [x] **SH-133.** Make `>|` override `noclobber`. Evidence: `noclobber_rejects_existing_regular_files_but_allows_force_append_and_devices`. **Verified (A).**
- [x] **SH-134.** Use append semantics for `>>`, including creation of absent files. Evidence: `append_preserves_existing_output_and_force_write_replaces_it`. **Verified (A).**
- [x] **SH-135.** Open `<>` for both reading and writing, creating an absent file where required. Evidence: `read_write_redirection_creates_files_without_truncating_existing_files`. **Verified (A).**
- [x] **SH-136.** Use quote removal to determine the here-document delimiter. Evidence: `here_document_quotes_and_tab_stripping_control_expansion`, `continued_here_delimiters_keep_their_quoting_mode`. **Verified (A).**
- [x] **SH-137.** Disable body expansion if any delimiter character was quoted. Evidence: `here_document_quotes_and_tab_stripping_control_expansion`, `continued_here_delimiters_keep_their_quoting_mode`. **Verified (A).**
- [x] **SH-138.** Expand unquoted bodies with the prescribed backslash, parameter, arithmetic, and substitution rules. Evidence: `here_document_joins_lines_before_testing_the_delimiter`, `nested_substitution_reads_its_own_here_documents`. **Verified for the named cases (B).**
- [x] **SH-139.** Implement `<<-` tab stripping for body and delimiter without stripping spaces. Evidence: `here_document_quotes_and_tab_stripping_control_expansion`. **Verified (A).**
- [x] **SH-140.** Require the correct standalone ending delimiter and collect successive bodies in order. Evidence: `here_document_joins_lines_before_testing_the_delimiter`, `here_document_bodies_are_read_in_order_but_only_expanded_if_executed`. **Verified (A).**
- [x] **SH-141.** Test large here-documents without relying on seekable input. Evidence: `here_document_larger_than_a_pipe_buffer_is_delivered_in_full`. **Verified (A).**
- [x] **SH-142.** Test joining and delimiter detection at escaped newlines. Evidence: `here_document_joins_lines_before_testing_the_delimiter`. **Verified (A).**
- [x] **SH-143.** Duplicate input with `<&` only from an appropriate open descriptor. Evidence: `closed_duplication_sources_fail_without_running_the_utility`, `simple_words_and_redirect_productions`. **Verified (A).**
- [x] **SH-144.** Duplicate output with `>&` only from an appropriate open descriptor. Evidence: `closed_duplication_sources_fail_without_running_the_utility`, `descriptor_duplication_obeys_redirection_order_and_uses_the_pipeline`. **Verified (A).**
- [x] **SH-145.** Close the specified descriptor with `<&-` or `>&-`, including an already-closed descriptor. Evidence: `default_redirects_create_truncate_and_close_the_expected_descriptors`, `closing_an_inherited_descriptor_is_local_to_one_command`. **Verified (A).**
- [x] **SH-146.** Distinguish redirection errors from command failures. Evidence: `closed_duplication_sources_fail_without_running_the_utility`, `failed_input_redirect_skips_the_command_and_leaves_input_intact`. **Verified (A).**
- [ ] **SH-147.** Enforce `noclobber` for each relevant file type and audit the required atomicity. `create_new` atomically checks and creates a missing path; the fallback never truncates and checks the file type again on the opened descriptor. §2.7.2 permits the file type check to be non-atomic. Verified on macOS arm64: existing regular files and symlinks, dangling links (permitted rejection), devices (`/dev/null`), FIFOs with and without links, `>|`/`>>`, exclusive two-writer creation, and preservation of regular-file bytes while a link is repeatedly switched between file and device (`dbbf47c`). No privileged block-device fixture run; the swap test stresses the race without assuming a particular schedule.

## [§2.8 — Errors and status](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_08)

- [x] **SH-148.** Test syntax errors independently from expansion errors and assignment errors. Evidence: `syntax_expansion_and_assignment_fail_at_their_distinct_boundaries`. **Verified for the named cases (B).**
- [x] **SH-149.** Test redirection errors for special builtins, compound commands, functions, and ordinary utilities. Evidence: `special_builtins_take_precedence_and_failed_redirection_prevents_assignment`, `compound_and_function_redirects_are_ordered_and_scoped`, `failed_input_redirect_skips_the_command_and_leaves_input_intact`. **Verified for the named cases (B).**
- [x] **SH-150.** Check special-builtin errors when invoked directly versus through `command`. Evidence: `direct_special_builtin_errors_exit_noninteractive_but_command_errors_do_not`. **Verified for the named cases (B).**
- [x] **SH-151.** Apply error rules in a subshell without exiting its parent environment. Evidence: `fatal_expansion_only_exits_its_stage`, `exec_failure_terminates_only_its_noninteractive_environment`. **Verified for the named cases (B).**
- [x] **SH-152.** Check the status when the command cannot be found (127). Evidence: `distinguishes_missing_and_unexecutable_commands`. **Verified for the named cases (B).**
- [x] **SH-153.** Check the status when a found command cannot execute (126). Evidence: `distinguishes_missing_and_unexecutable_commands`. **Verified for the named cases (B).**
- [x] **SH-154.** Check signal-derived statuses and the requirements for distinguishing signal termination. Evidence: `status_from_a_signaled_utility_differs_from_its_signal_number`, `exec_replaces_name_argument_vector_and_wait_status`. **Verified for the named cases (B).**
- [x] **SH-155.** Check exit status for normal execution and command(s) with no command name. Evidence: `command_status_streams_arguments_and_side_effects`, `empty_command_words_and_assignment_only_status_follow_expansion`. **Verified for the named cases (B).**
- [ ] **SH-156.** Audit every row of the interactive/noninteractive error matrix and its stderr, exit, and continuation columns. The §2.8.1 table runs in `-c` and `-ic`; the command-read row uses `-s` and `-is` with a real directory read failure and an `EXIT` trap. Verified required diagnostics, command-not-found status 127, utility classes, `command` and `.` exceptions, and continuation. Fixed `-ic` syntax recovery and interactive read-failure exit handling, including the editor read-error path (`1a590b5`). Normal PTY coverage was run separately; no failing kernel-input injection was performed through a PTY.

## [§2.9 — Command execution](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_09)

- [x] **SH-157.** Process assignment words and redirects at the correct stage relative to other words. Evidence: `assignment_prefixes_apply_after_arguments_and_redirections`, `argument_substitution_reads_output_file_before_redirection_truncates_it`. **Verified for the named cases (B).**
- [x] **SH-158.** Continue looking for a command name after a word expands to zero fields. Evidence: `empty_command_words_and_assignment_only_status_follow_expansion`. **Verified for the named cases (B).**
- [x] **SH-159.** Recognize declaration utilities and apply assignment-context expansion only where required. Evidence: `declaration_context_preserves_assignment_values_but_not_regular_operands`. **Verified for the named cases (B).**
- [x] **SH-160.** Check expansion of regular arguments after command-name identification. Evidence: `empty_command_words_and_assignment_only_status_follow_expansion`, `declaration_context_preserves_assignment_values_but_not_regular_operands`. **Verified for the named cases (B).**
- [x] **SH-161.** Check expansion and scope of assignments before a special builtin. Evidence: `assignment_prefixes_have_command_local_scope_except_for_special_builtins`, `special_builtins_take_precedence_and_failed_redirection_prevents_assignment`. **Verified for the named cases (B).**
- [x] **SH-162.** Check temporary exported assignments before external commands and ordinary utilities. Evidence: `assignment_prefixes_have_command_local_scope_except_for_special_builtins`. **Verified for the named cases (B).**
- [x] **SH-163.** Check assignment scope and permitted alternatives on function invocation. Evidence: `assignment_prefixes_have_command_local_scope_except_for_special_builtins`, `functions_restore_locals_and_arguments`. **Verified for the named cases (B).**
- [x] **SH-164.** Check assignment-only commands and their visibility to later assignments. Evidence: `empty_command_words_and_assignment_only_status_follow_expansion`. **Verified for the named cases (B).**
- [x] **SH-165.** Check assignment-only status with and without command substitutions. Evidence: `empty_command_words_and_assignment_only_status_follow_expansion`. **Verified for the named cases (B).**
- [ ] **SH-166.** Apply redirects for a command with no name in the required environment. Evidence: `simple_words_and_redirect_productions`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-167.** Audit behavior for the reserved command-name table in §2.9.1.4 without treating it as a builtin mandate. Audit: Pass (scope): §2.9.1.4's reserved command-name table is not an implementation list. README's implemented-utility documentation and actual dispatch remain separate.
- [ ] **SH-168.** Invalidate a remembered path as required after PATH assignment and retry a stale hit. Audit: Pass: hash_remembers_paths_and_retries_stale_entries_including_in_workers exercises both PATH reassignment and stale retry.
- [x] **SH-169.** Bypass PATH for a command containing `/`. Evidence: `path_entries_use_current_relative_and_default_lookup`, `exec_replaces_name_argument_vector_and_wait_status`. **Verified for the named cases (B).**
- [x] **SH-170.** Preserve the required argument zero and complete argument vector for external execution. Evidence: `exec_replaces_name_argument_vector_and_wait_status`. **Verified for the named cases (B).**
- [x] **SH-171.** Differentiate ENOENT, search failure, non-executable targets, and ENOEXEC. Evidence: `distinguishes_missing_and_unexecutable_commands`, `executable_data_and_missing_interpreters_do_not_fall_back_to_scripts`. **Verified for the named cases (B).**
- [x] **SH-172.** Interpret executable text natively after ENOEXEC for both searched commands and explicit paths; reject probable binary files without a host-shell fallback. Evidence: `enoexec_interprets_text_in_zledsh_for_paths_and_path_searches`, `executable_data_and_missing_interpreters_do_not_fall_back_to_scripts` (`39e9530`). **Verified (A).**
- [x] **SH-173.** Replace the current execution environment for `exec`; isolate ordinary external utility execution. Evidence: `exec_replaces_the_same_process_with_redirected_descriptors`, `exec_failure_terminates_only_its_noninteractive_environment`. **Verified for the named cases (B).**
- [x] **SH-174.** Connect pipeline descriptors before per-command redirects. Evidence: `pipeline_input_can_be_overridden_by_an_explicit_redirect`. **Verified for the named cases (B).**
- [ ] **SH-175.** Audit which pipeline processes must be waited for. Evidence: `passes_more_than_a_pipe_buffer_and_closes_unused_ends`, `pipeline_waits_for_an_earlier_stage_before_reporting_completion`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-176.** Test each combination of `pipefail`, `!`, and stage success/failure in the status matrix. Evidence: `pipeline_status_matrix_covers_pipefail_negation_and_stage_failures`. **Verified for the named cases (B).**
- [x] **SH-177.** Sample `pipefail` at the specified point even if a stage later changes it. Evidence: `background_pipeline_remembers_pipefail_from_invocation`. **Verified for the named cases (B).**
- [ ] **SH-178.** Parse separators, terminators, newline placement, and AND-OR precedence. Evidence: `and_or_and_sequential_lists_report_the_last_executed_status`, `programs_lists_and_pipelines`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-179.** Verify left-to-right short-circuit evaluation and unexpanded skipped commands. Evidence: `boolean_lists_short_circuit_with_pipeline_status`, `asynchronous_and_or_lists_short_circuit_and_keep_wait_status`. **Verified for the named cases (B).**
- [x] **SH-180.** Run asynchronous AND-OR lists without waiting and return their prescribed status. Evidence: §2.9.3.1: `asynchronous_and_or_lists_do_not_wait_before_starting_the_next_list` uses a release file created by a second list, checks immediate status 0, and waits for both distinct IDs and statuses. (`9ade824`) **Verified for the named cases (B).**
- [x] **SH-181.** Test background stdin behavior with job control disabled and explicit redirection overriding the default. Evidence: `noninteractive_background_stdin_defaults_to_null_unless_redirected`. **Verified for the named cases (B).**
- [x] **SH-182.** Return the designated status for sequential lists, AND lists, and OR lists. Evidence: `and_or_and_sequential_lists_report_the_last_executed_status`. **Verified for the named cases (B).**
- [x] **SH-183.** Isolate parenthesized lists from the parent environment. Evidence: `parenthesized_group_isolates_state_and_exit`. **Verified for the named cases (B).**
- [x] **SH-184.** Execute brace groups in the current environment. Evidence: `brace_group_runs_in_the_live_shell`. **Verified for the named cases (B).**
- [x] **SH-185.** Apply compound redirections to the correct execution scope. Evidence: `compound_and_function_redirects_are_ordered_and_scoped`. **Verified for the named cases (B).**
- [x] **SH-186.** Expand `for` words once as specified; iterate over quoted positional arguments when `in` is omitted. Evidence: `for_expands_initial_words_once_and_preserves_implicit_positionals`. **Verified for the named cases (B).**
- [x] **SH-187.** Test loop assignment, empty lists, and final `for` status. Evidence: `compound_commands_report_selected_body_status_or_zero`. **Verified for the named cases (B).**
- [x] **SH-188.** Expand a `case` subject and each tested pattern in their distinct contexts. Evidence: `case_subject_is_not_split_and_pattern_quotes_remain_significant`. **Verified for the named cases (B).**
- [x] **SH-189.** Test the first matching `case` clause, `;;`, `;&`, optional final terminator, and no-match status. Evidence: `case_selects_the_first_match_and_expands_only_the_chosen_body`, `case_fallthrough_runs_bodies_without_expanding_their_patterns`, `compound_commands_report_selected_body_status_or_zero`. **Verified for the named cases (B).**
- [x] **SH-190.** Test `if`, `elif`, and `else` evaluation order, skipped branches, and final status. Evidence: `compound_commands_report_selected_body_status_or_zero`, `compounds_and_case_alternatives`. **Verified for the named cases (B).**
- [x] **SH-191.** Test `while` condition, body, zero-iteration status, and final status. Evidence: `compound_commands_report_selected_body_status_or_zero`. **Verified for the named cases (B).**
- [x] **SH-192.** Test `until` condition, body, zero-iteration status, and final status. Evidence: `compound_commands_report_selected_body_status_or_zero`. **Verified for the named cases (B).**
- [x] **SH-193.** Delay function-body execution and attached redirections until invocation. Evidence: `functions_accept_compound_bodies_and_defer_their_redirections`, `compound_and_function_redirects_are_ordered_and_scoped`. **Verified for the named cases (B).**
- [x] **SH-194.** Set function positional parameters without changing `$0`, then restore caller parameters. Evidence: `functions_accept_compound_bodies_and_defer_their_redirections`, `functions_restore_locals_and_arguments`. **Verified for the named cases (B).**
- [x] **SH-195.** Check function return status and redirections on each invocation. Evidence: `functions_restore_locals_and_arguments`, `functions_accept_compound_bodies_and_defer_their_redirections`, `compound_and_function_redirects_are_ordered_and_scoped`. **Verified for the named cases (B).**
- [ ] **SH-196.** Resolve special builtins, functions, intrinsic utilities, and PATH hits in the prescribed order. Verified shadowing, `command` bypass, first PATH hit, literal paths, stale remembered paths, and special builtin precedence (`7d0b40e` and existing hash and special-builtin regressions).
- [ ] **SH-197.** Audit PATH-associated builtins and functions separately from intrinsic utilities. §2.9.1.4 makes directory association conditional on providing such implementations. zledsh installs none; all native non-special builtins are documented as implementation-defined intrinsics. Verified native names and the separate ordinary PATH lookup stage (`7d0b40e`).
- [ ] **SH-198.** Audit child execution with closed or misdirected standard descriptors. Child-side tests exercise fd 0 opened write-only, fds 1 and 2 opened read-only, and explicit closure of all three. Verified failure/no corruption for wrong-direction I/O without requiring a specific file when a child starts with a closed descriptor (`7d0b40e`).
- [ ] **SH-199.** Track the last asynchronous process ID with the prescribed retention limits. Retain completed statuses up to the platform CHILD_MAX limit (128 fallback if indeterminate); the bounded test drives the same eviction with capacity two and verifies latest PID, retained statuses, and consumed/unknown status 127. Existing tests verify scope and bg/fg PID transitions (`7d0b40e`).
- [ ] **SH-200.** Check asynchronous notifications and the job-control-dependent cases in §2.9.3.1. Monitor controls inherited vs `/dev/null` stdin for pipelines and compound lists; asynchronous lists are no longer killed at shell exit. PTY tests verify launch announcements, prompt-time notices, opt-in completion notices during idle editor and canonical input, and notification while `wait` is blocked without consuming the other job’s status (`7d0b40e`, `db62588`, `6aabacf`). Broader job-control transitions, stop notices, and signal-disposition requirements are tracked separately.
- [ ] **SH-201.** Recognize the required function definition syntax and validate function names. Verified unquoted portable names, spaces/newlines in the header, quoted and invalid spellings, nonempty parentheses and non-compound body rejection with no side effects (`7d0b40e`). Existing fixtures cover reserved names and deferred function-body redirections. Definitions using special builtin names are outside the application contract; special builtins still win lookup.

## [§2.10 — Grammar](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_10)

- [x] **SH-202.** Audit lexical classification of newline, operators, standalone IO numbers, and ordinary tokens. Evidence: `quoted_and_spaced_numbers_are_arguments_not_redirect_prefixes`, `programs_lists_and_pipelines`, `token_boundaries_distinguish_comments_blanks_operators_and_eof`. **Verified for the named cases (B).**
- [x] **SH-203.** Audit rule 2: filename redirect operands. Evidence: `simple_words_and_redirect_productions`, `assignments_redirection_operands_and_here_documents_do_not_split`. **Verified for the named cases (B).**
- [x] **SH-204.** Audit rule 3: quote removal for here-document delimiters. Evidence: `continued_here_delimiters_keep_their_quoting_mode`, `here_document_quotes_and_tab_stripping_control_expansion`. **Verified (A).**
- [x] **SH-205.** Audit rule 4: `esac` and case item termination. Evidence: `compounds_and_case_alternatives`. **Verified for the named cases (B).**
- [x] **SH-206.** Audit rule 5: name recognition after `for`. Evidence: `continued_function_and_for_names_are_recognized`. **Verified for the named cases (B).**
- [x] **SH-207.** Audit rule 6a: `in` after the case subject. Evidence: `compounds_and_case_alternatives`. **Verified for the named cases (B).**
- [x] **SH-208.** Audit rule 6b: `in` and `do` in `for` syntax. Evidence: `for_headers_accept_inline_do_and_linebreak_before_in`. **Verified for the named cases (B).**
- [x] **SH-209.** Audit rules 7a and 7b: first-word and later assignment-word classification. Evidence: `continued_assignment_and_io_number_keep_their_token_classes`, `simple_words_and_redirect_productions`, `declaration_context_preserves_assignment_values_but_not_regular_operands`. **Verified for the named cases (B).**
- [x] **SH-210.** Audit rule 9: no expansion while collecting the function body. Evidence: `functions_accept_compound_bodies_and_defer_their_redirections`. **Verified (A).**
- [ ] **SH-211.** Audit grammar production `program`, alternative 1 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-212.** Audit grammar production `program`, alternative 2 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-213.** Audit grammar production `complete_commands`, alternative 1 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-214.** Audit grammar production `complete_commands`, alternative 2 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-215.** Audit grammar production `complete_command`, alternative 1 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-216.** Audit grammar production `complete_command`, alternative 2 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-217.** Audit grammar production `list`, alternative 1 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-218.** Audit grammar production `list`, alternative 2 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-219.** Audit grammar production `and_or`, alternative 1 of 3. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-220.** Audit grammar production `and_or`, alternative 2 of 3. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-221.** Audit grammar production `and_or`, alternative 3 of 3. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-222.** Audit grammar production `pipeline`, alternative 1 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-223.** Audit grammar production `pipeline`, alternative 2 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-224.** Audit grammar production `pipe_sequence`, alternative 1 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-225.** Audit grammar production `pipe_sequence`, alternative 2 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-226.** Audit grammar production `command`, alternative 1 of 4. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-227.** Audit grammar production `command`, alternative 2 of 4. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-228.** Audit grammar production `command`, alternative 3 of 4. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-229.** Audit grammar production `command`, alternative 4 of 4. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-230.** Audit grammar production `compound_command`, alternative 1 of 7. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-231.** Audit grammar production `compound_command`, alternative 2 of 7. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-232.** Audit grammar production `compound_command`, alternative 3 of 7. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-233.** Audit grammar production `compound_command`, alternative 4 of 7. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-234.** Audit grammar production `compound_command`, alternative 5 of 7. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-235.** Audit grammar production `compound_command`, alternative 6 of 7. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-236.** Audit grammar production `compound_command`, alternative 7 of 7. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-237.** Audit grammar production `subshell`. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-238.** Audit grammar production `compound_list`, alternative 1 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-239.** Audit grammar production `compound_list`, alternative 2 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-240.** Audit grammar production `term`, alternative 1 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-241.** Audit grammar production `term`, alternative 2 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [x] **SH-242.** Audit grammar production `for_clause`, alternative 1 of 4. Evidence: `for_headers_accept_inline_do_and_linebreak_before_in`. **Verified for the named cases (B).**
- [x] **SH-243.** Audit grammar production `for_clause`, alternative 2 of 4. Evidence: `for_headers_accept_inline_do_and_linebreak_before_in`. **Verified for the named cases (B).**
- [x] **SH-244.** Audit grammar production `for_clause`, alternative 3 of 4. Evidence: `for_headers_accept_inline_do_and_linebreak_before_in`. **Verified for the named cases (B).**
- [x] **SH-245.** Audit grammar production `for_clause`, alternative 4 of 4. Evidence: `for_headers_accept_inline_do_and_linebreak_before_in`. **Verified for the named cases (B).**
- [ ] **SH-246.** Audit grammar production `name`. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-247.** Audit grammar production `in`. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-248.** Audit grammar production `wordlist`, alternative 1 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-249.** Audit grammar production `wordlist`, alternative 2 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-250.** Audit grammar production `case_clause`, alternative 1 of 3. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-251.** Audit grammar production `case_clause`, alternative 2 of 3. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-252.** Audit grammar production `case_clause`, alternative 3 of 3. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-253.** Audit grammar production `case_list_ns`, alternative 1 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-254.** Audit grammar production `case_list_ns`, alternative 2 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-255.** Audit grammar production `case_list`, alternative 1 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-256.** Audit grammar production `case_list`, alternative 2 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-257.** Audit grammar production `case_item_ns`, alternative 1 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-258.** Audit grammar production `case_item_ns`, alternative 2 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-259.** Audit grammar production `case_item`, alternative 1 of 4. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-260.** Audit grammar production `case_item`, alternative 2 of 4. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-261.** Audit grammar production `case_item`, alternative 3 of 4. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-262.** Audit grammar production `case_item`, alternative 4 of 4. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-263.** Audit grammar production `pattern_list`, alternative 1 of 3. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-264.** Audit grammar production `pattern_list`, alternative 2 of 3. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-265.** Audit grammar production `pattern_list`, alternative 3 of 3. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-266.** Audit grammar production `if_clause`, alternative 1 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-267.** Audit grammar production `if_clause`, alternative 2 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-268.** Audit grammar production `else_part`, alternative 1 of 3. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-269.** Audit grammar production `else_part`, alternative 2 of 3. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-270.** Audit grammar production `else_part`, alternative 3 of 3. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-271.** Audit grammar production `while_clause`. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-272.** Audit grammar production `until_clause`. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-273.** Audit grammar production `function_definition`. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-274.** Audit grammar production `function_body`, alternative 1 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-275.** Audit grammar production `function_body`, alternative 2 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-276.** Audit grammar production `fname`. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-277.** Audit grammar production `brace_group`. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-278.** Audit grammar production `do_group`. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-279.** Audit grammar production `simple_command`, alternative 1 of 5. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-280.** Audit grammar production `simple_command`, alternative 2 of 5. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-281.** Audit grammar production `simple_command`, alternative 3 of 5. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-282.** Audit grammar production `simple_command`, alternative 4 of 5. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-283.** Audit grammar production `simple_command`, alternative 5 of 5. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-284.** Audit grammar production `cmd_name`. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-285.** Audit grammar production `cmd_word`. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-286.** Audit grammar production `cmd_prefix`, alternative 1 of 4. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-287.** Audit grammar production `cmd_prefix`, alternative 2 of 4. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-288.** Audit grammar production `cmd_prefix`, alternative 3 of 4. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-289.** Audit grammar production `cmd_prefix`, alternative 4 of 4. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-290.** Audit grammar production `cmd_suffix`, alternative 1 of 4. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-291.** Audit grammar production `cmd_suffix`, alternative 2 of 4. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-292.** Audit grammar production `cmd_suffix`, alternative 3 of 4. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-293.** Audit grammar production `cmd_suffix`, alternative 4 of 4. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-294.** Audit grammar production `redirect_list`, alternative 1 of 2. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-295.** Audit grammar production `redirect_list`, alternative 2 of 2. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-296.** Audit grammar production `io_redirect`, alternative 1 of 6. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-297.** Audit grammar production `io_redirect`, alternative 2 of 6. Acceptance evidence: `simple_words_and_redirect_productions`.
- [x] **SH-298.** Audit grammar production `io_redirect`, alternative 3 of 6. Audit: Pass (optional unsupported): syntax::redirect recognizes numeric descriptors, not IO_LOCATION file operands. This production is optional under §2.10.2, not a missing required form. **Optional (Issue 8).**
- [ ] **SH-299.** Audit grammar production `io_redirect`, alternative 4 of 6. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-300.** Audit grammar production `io_redirect`, alternative 5 of 6. Acceptance evidence: `simple_words_and_redirect_productions`.
- [x] **SH-301.** Audit grammar production `io_redirect`, alternative 6 of 6. Audit: Pass (optional unsupported): syntax::redirect also does not implement IO_LOCATION here-input; numeric here-input has acceptance coverage. **Optional (Issue 8).**
- [ ] **SH-302.** Audit grammar production `io_file`, alternative 1 of 7. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-303.** Audit grammar production `io_file`, alternative 2 of 7. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-304.** Audit grammar production `io_file`, alternative 3 of 7. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-305.** Audit grammar production `io_file`, alternative 4 of 7. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-306.** Audit grammar production `io_file`, alternative 5 of 7. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-307.** Audit grammar production `io_file`, alternative 6 of 7. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-308.** Audit grammar production `io_file`, alternative 7 of 7. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-309.** Audit grammar production `filename`. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-310.** Audit grammar production `io_here`, alternative 1 of 2. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-311.** Audit grammar production `io_here`, alternative 2 of 2. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-312.** Audit grammar production `here_end`. Acceptance evidence: `simple_words_and_redirect_productions`.
- [ ] **SH-313.** Audit grammar production `newline_list`, alternative 1 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-314.** Audit grammar production `newline_list`, alternative 2 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-315.** Audit grammar production `linebreak`, alternative 1 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-316.** Audit grammar production `linebreak`, alternative 2 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-317.** Audit grammar production `separator_op`, alternative 1 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-318.** Audit grammar production `separator_op`, alternative 2 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-319.** Audit grammar production `separator`, alternative 1 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-320.** Audit grammar production `separator`, alternative 2 of 2. Acceptance evidence: `programs_lists_and_pipelines`.
- [ ] **SH-321.** Audit grammar production `sequential_sep`, alternative 1 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-322.** Audit grammar production `sequential_sep`, alternative 2 of 2. Acceptance evidence: `compounds_and_case_alternatives`.
- [ ] **SH-323.** Audit grammar rule 1: reserved words in command-name and reserved-word-only positions. Verified literal, continued, quoted, expanded, and alias-collision spellings. Rule 7a applies before any prefix; rule 7b permits ordinary command words after a redirection or assignment prefix (`c5b7bf5`).
- [ ] **SH-324.** Audit rule 8: function-name classification. Verified portable and continued NAME tokens, independence from variable names, and rejection of quoted, escaped, reserved, expansion, assignment-like and invalid Name spellings in a function header (`c5b7bf5`).
- [ ] **SH-325.** Check acceptance and rejection against the published grammar productions. Added `compound_list` acceptance before closing keywords without a trailing separator, and a rejection matrix for lists, pipelines, compound commands, function headers and redirections. Invalid complete commands do not create the side-effect file. Optional `IO_LOCATION` and unspecified extensions were not used as required cases (`c5b7bf5`).

## [§2.11 — Job control](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_11)

- [ ] **SH-326.** Audit pipelines where some commands execute in the current shell. Evidence: `compound_and_function_stages_inherit_pipes_but_isolate_state`, `builtins_pipe_output_without_changing_parent_state`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-327.** Give foreground jobs terminal ownership and restore shell ownership on completion or stop. Evidence: `foreground_signals_resume_and_restore`, `pipeline_stops_and_resumes_as_a_foreground_group`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-328.** Check foreground process-group initialization for an interactive shell with a controlling terminal. The shell makes itself a group leader when needed and hands its group the terminal. Verified both direct session-leader startup and startup under the PTY supervisor (`f6d8d93`).
- [ ] **SH-329.** Check the startup case where the invoking group is not foreground, including retry after continuation. A real controlling-terminal supervisor observes SIGTTIN before giving the shell the terminal and sending SIGCONT; the shell then reaches its prompt (`f6d8d93`).
- [ ] **SH-330.** Separate multiple asynchronous AND-OR lists into jobs as specified. A PTY fixture launches two compound lists with a sequential command between them, observes distinct job IDs, and collects distinct statuses (`f6d8d93`).
- [ ] **SH-331.** Place processes in the prescribed foreground or background process groups. Child probes check the foreground group and membership in two independently waitable background groups. Bringing a stopped reader to the foreground hands off the TTY before its read succeeds (`f6d8d93`).
- [ ] **SH-332.** Assign background job numbers and associated process IDs. In monitor mode the last stage leads a background pipeline, so its group ID, `jobs -p`, and `$!` agree. Job numbering remains monotonic; reuse is not required (`f6d8d93`).
- [ ] **SH-333.** Create suspended jobs on the specified signals, including shell-versus-child stop distinctions. PTY coverage distinguishes a shell stopped in a builtin from a suspended child job and exercises SIGSTOP, Ctrl+Z/SIGTSTP, SIGTTIN, and SIGTTOU with `stty tostop`. Normal foreground exit preserves intentional terminal changes; suspension restores shell modes (`f6d8d93`, `a8c7a54`).
- [ ] **SH-334.** Preserve terminal attributes for a stopped foreground job and restore them on continuation. The existing PTY probe disables ECHO and asserts it is still disabled after `fg`; the supervisor verifies the terminal modes are restored on shell exit (`f6d8d93` audit).
- [ ] **SH-335.** Handle stops of existing background jobs and the notification timing rules. Verified immediate and deferred stop notices with `-b` on/off, a stopped pipeline member, and a child-only stop relayed by a monitored AND-OR worker. Workers relay child stops as SIGSTOP on the worker itself (`212477f`, `a8c7a54`).
- [ ] **SH-336.** Honor prescribed statuses and current/previous job transitions when jobs finish or are moved to the foreground. Verified +/− reassignment across start, suspend, bg, signal termination and fg; signal-aware status lines show the command and signal; jobs and fg remove reported/foregrounded IDs while completion notices preserve wait status (`f6d8d93`, `a8c7a54`).
- [ ] **SH-337.** Check supported job-ID spellings individually against XBD Job ID. Numeric and current/previous selectors remain supported. Added command-prefix and substring selectors with ambiguity rejection, and verified lookup for active asynchronous jobs and a suspended foreground pipeline (`f6d8d93`).
- [ ] **SH-338.** Check explicit exit behavior on the first and subsequent exit attempts with stopped jobs. The first `exit` warns and leaves the shell running; an immediate second `exit` succeeds. Verified on a real PTY (`f6d8d93`).

## [§2.12 — Signals](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_12)

- [x] **SH-339.** Honor inherited signal actions subject to the specified shell rules. Evidence: `ignored_signals_survive_subshells_and_cannot_be_reset_on_noninteractive_entry`. **Verified for the named cases (B).**
- [x] **SH-340.** Defer a caught trap while waiting for a foreground utility. Evidence: `trapped_signal_runs_after_foreground_completion_and_interrupts_wait`. **Verified for the named cases (B).**
- [x] **SH-341.** Interrupt the `wait` builtin with a status greater than 128, then run the trap. Evidence: `trapped_signal_runs_after_foreground_completion_and_interrupts_wait`. **Verified for the named cases (B).**
- [ ] **SH-342.** Do not assume an order for multiple pending trapped signals. Evidence: `returning_from_one_trap_does_not_drop_another_pending_trap`. **Named fixtures passed (B); full row not dispositioned.**

## [§2.13 — Execution environments](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_13)

- [x] **SH-343.** Pass only the prescribed state into external utility environments. Evidence: `inherited_exported_values_are_updated_but_invalid_names_are_not_shell_names`, `pipeline_builtins_keep_unexported_variables_out_of_child_environments`, `exec_replaces_the_same_process_with_redirected_descriptors`. **Verified for the named cases (B).**
- [x] **SH-344.** Reset caught traps and retain ignored traps in subshells as specified. Evidence: `exit_traps_run_in_the_final_environment_and_reset_in_workers`, `ignored_signals_survive_subshells_and_cannot_be_reset_on_noninteractive_entry`. **Verified for the named cases (B).**
- [x] **SH-345.** Prevent child modifications from altering the parent unless the command executes in the parent shell. Evidence: `compound_and_function_stages_inherit_pipes_but_isolate_state`, `command_substitution_isolates_state_and_captures_status_and_stdout`, `brace_group_runs_in_the_live_shell`. **Verified for the named cases (B).**
- [x] **SH-346.** Audit the permitted choices for subshell versus parent execution of pipeline commands. Evidence: `compound_and_function_stages_inherit_pipes_but_isolate_state`, `builtins_pipe_output_without_changing_parent_state`. **Verified for the named cases (B).**
- [ ] **SH-347.** Audit inheritance of open files and descriptors, current directory, umask, resource limits, traps, parameters, options, functions, aliases, and known process IDs. Verified shared descriptor offsets and redirections (including command-substitution stdin, fd 4/5, closed stdin and a real controlling terminal); separately verified cwd, creation mask, file-size limits, and exported/temporary versus private variables in an external utility. Caught traps reset and ignored signals remain ignored. Worker state and PID scope are covered below (`fcb85a9`).
- [ ] **SH-348.** Duplicate shell state into subshell environments where required. Verified variables and positionals, functions, aliases, and options in parenthesized, command-substitution, pipeline and asynchronous workers, and isolated mutations. Verified no inherited EXIT action runs, existing trap-listing behavior is preserved, and a parent PID is not waitable in a subshell but remains waitable in its parent (`fcb85a9`).

## [§2.14 — Pattern notation](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_14)

- [x] **SH-349.** Match an ordinary pattern character literally. Evidence: `case_subject_is_not_split_and_pattern_quotes_remain_significant`, `case_selects_the_first_match_and_expands_only_the_chosen_body`. **Verified for the named cases (B).**
- [x] **SH-350.** Honor shell quoting and the backslash rule for patterns supplied outside shell syntax. Evidence: `case_subject_is_not_split_and_pattern_quotes_remain_significant`, `backslashes_from_unquoted_expansions_can_escape_pattern_characters`. **Verified for the named cases (B).**
- [x] **SH-351.** Make `?` match one character and `*` match zero or more. Evidence: `wildcard_widths_distinguish_zero_one_and_many_characters`, `locale_selects_character_matching_with_lc_all_precedence`. **Verified for the named cases (B).**
- [ ] **SH-352.** Implement bracket matching and negation, including literal `]` and `-` positions. Evidence: `bracket_expressions_match_lists_ranges_negation_and_classes`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-353.** Distinguish malformed and unspecified bracket forms from required matches. Evidence: `bracket_expressions_match_lists_ranges_negation_and_classes`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-354.** Keep wildcard matches within a pathname component. Evidence: `pathname_components_and_explicit_leading_dots`.
- [ ] **SH-355.** Require explicit matching of a leading period in each pathname component. Evidence: `pathname_components_and_explicit_leading_dots`.
- [x] **SH-356.** Leave unmatched pathname patterns intact. Evidence: `basic_patterns_expand_and_unmatched_patterns_are_unchanged`, `backslashes_from_unquoted_expansions_can_escape_pattern_characters`. **Verified for the named cases (B).**
- [ ] **SH-357.** Sort successful pathname matches by current collation with the required tie break. Evidence: `pathname_order_follows_collation_category`, `matches_are_sorted_per_pattern_in_c_locale`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-358.** Test trailing slashes and valid path components without inventing recursion for `**`. Evidence: `pathname_trailing_slash_requires_a_directory_and_double_star_is_not_recursive`. **Verified for the named cases (B).**
- [ ] **SH-359.** Audit ranges, character classes, equivalence classes, and collating symbols against the applicable locale rules. Existing C range/class fixtures and installed Czech locale checks cover `[[:digit:]]`, `[[=a=]]` (including `á`), and `[[.ch.]]` as a multicharacter element on Darwin and glibc. Other bracket data is delegated to the host matcher (`a5fa0d5`).
- [ ] **SH-360.** Match runs of patterns with the prescribed matching and locale rules. Verified Czech `ch` plus a wildcard and character class, and shortest/longest trimming. Shift-JIS trimming now uses the active locale's character boundaries; pure `?`/`*` runs do not fall back to counting bytes on a valid string. Mixed patterns still use the host matcher (`a5fa0d5`).
- [ ] **SH-361.** Check directory permission failures and traversal errors against the prescribed behavior. Verified real EACCES as an unprivileged user, plus non-directory and symlink-loop branches. Denied branches do not prevent sibling matches. A final wildcard can enumerate a readable directory even when a literal or deeper pathname there requires denied search permission (`a5fa0d5`).

## [§2.15 — Special builtin contract](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_15)

- [x] **SH-362.** Check lookup precedence over functions and PATH utilities. Evidence: `special_builtin_dispatch_precedes_a_conflicting_path_utility` verifies special-builtin precedence with both collisions present. Ordinary builtin PATH association remains separate. macOS arm64 (`3ea70fd`). **Verified for the named cases (B).**
- [x] **SH-363.** Check prefix assignments for direct invocation and through `command`. Evidence: `command_suppresses_special_builtin_prefix_assignment_persistence` checks shell and child values during and after direct and wrapped `eval`. macOS arm64 (`8e0e3a4`). **Verified for the named cases (B).**
- [x] **SH-364.** Check which failures may or must abort the noninteractive shell. Evidence: `direct_special_builtin_errors_exit_noninteractive_but_command_errors_do_not`, `special_builtins_take_precedence_and_failed_redirection_prevents_assignment`. **Verified for the named cases (B).**
- [ ] **SH-365.** Apply relevant Utility Syntax Guidelines and each builtin’s stated exceptions. Per-utility inventory is in `docs/special-builtins.md`. Verified delimiters, repeated/grouped switches, declaration operands, and grouped `set -o`; no blanket delimiter is applied to utilities outside XBD 12.2 (`307f7f1`).
- [ ] **SH-366.** Validate the documented streams, exit statuses, and consequences of errors for each builtin. Tests exercise success for all fifteen special builtins, direct and wrapped error cases, interactive recovery, invalid trap conditions, and listing write failures. Unspecified outcomes are not asserted (`307f7f1`).

## [`break`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#break)

- [x] **SH-367.** Exit the innermost enclosing loop by default. Evidence: `loop_control_defaults_to_the_innermost_loop`. **Verified for the named cases (B).**
- [x] **SH-368.** Exit the specified number of lexically enclosing loops. Evidence: `break_two_exits_exactly_two_lexically_enclosing_loops`. **Verified for the named cases (B).**
- [x] **SH-369.** Check operand bounds, insufficient nesting, and behavior outside a loop. Evidence: `ignored_loop_and_return_contexts_have_documented_nonzero_diagnostics`, `loop_control_clamps_excessive_levels_to_the_outermost_loop`. **Verified for the named cases (B).**
- [x] **SH-370.** Return the prescribed status. Evidence: `loop_control_clamps_excessive_levels_to_the_outermost_loop`. **Verified for the named cases (B).**

## [`:`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#colon)

- [x] **SH-371.** Perform argument expansion and redirection normally, then do nothing. Evidence: `colon_expands_native_arguments_applies_redirects_and_returns_zero`. **Verified for the named cases (B).**
- [x] **SH-372.** Return zero after successful processing. Evidence: `colon_expands_native_arguments_applies_redirects_and_returns_zero`. **Verified for the named cases (B).**

## [`continue`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#continue)

- [x] **SH-373.** Resume the innermost enclosing loop by default. Evidence: `loop_control_defaults_to_the_innermost_loop`. **Verified for the named cases (B).**
- [x] **SH-374.** Select the specified enclosing loop and resume at its next iteration. Evidence: `loops_keep_state_and_control_nested_iterations`, `loop_control_clamps_excessive_levels_to_the_outermost_loop`. **Verified for the named cases (B).**
- [x] **SH-375.** Check operand bounds, insufficient nesting, and behavior outside a loop. Evidence: `ignored_loop_and_return_contexts_have_documented_nonzero_diagnostics`, `loop_control_clamps_excessive_levels_to_the_outermost_loop`. **Verified for the named cases (B).**
- [x] **SH-376.** Return the prescribed status. Evidence: `loop_control_clamps_excessive_levels_to_the_outermost_loop`, `loop_control_defaults_to_the_innermost_loop`. **Verified for the named cases (B).**

## [`.`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#dot)

- [x] **SH-377.** Read commands into the current environment. Evidence: `dot_searches_path_for_readable_files_without_falling_back_to_cwd`. **Verified for the named cases (B).**
- [x] **SH-378.** Search PATH for filenames that require a search, including readable non-executable files. Evidence: `dot_searches_path_for_readable_files_without_falling_back_to_cwd`. **Verified for the named cases (B).**
- [ ] **SH-379.** Check absolute, relative, and slash-containing operands against their own rules. Evidence: `dot_returns_last_status_and_empty_file_returns_zero`, `dot_searches_path_for_readable_files_without_falling_back_to_cwd`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-380.** Return the specified status for the last command or an empty file. Evidence: `dot_returns_last_status_and_empty_file_returns_zero`. **Verified for the named cases (B).**
- [ ] **SH-381.** Check missing/unreadable input and syntax failure in interactive and noninteractive modes. Verified each case, including real EACCES under unprivileged users (`307f7f1`).

## [`eval`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#eval)

- [x] **SH-382.** Join arguments with one space between them. Evidence: `eval_joins_operands_and_returns_the_evaluated_status`. **Verified for the named cases (B).**
- [x] **SH-383.** Parse and execute the resulting command in the current environment. Evidence: `eval_joins_operands_and_returns_the_evaluated_status`, `eval_runs_native_code_with_current_state_and_redirects`. **Verified for the named cases (B).**
- [x] **SH-384.** Return zero for no arguments or only null arguments. Evidence: `eval_joins_operands_and_returns_the_evaluated_status`. **Verified for the named cases (B).**
- [x] **SH-385.** Return the evaluated command's status and apply syntax-error rules. Evidence: `eval_joins_operands_and_returns_the_evaluated_status`, `eval_runs_native_code_with_current_state_and_redirects`, `direct_special_builtin_errors_exit_noninteractive_but_command_errors_do_not`. **Verified for the named cases (B).**

## [`exec`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#exec)

- [x] **SH-386.** Replace the shell process for a successful command. Evidence: `exec_replaces_the_same_process_with_redirected_descriptors`. **Verified for the named cases (B).**
- [x] **SH-387.** Keep redirections in the shell when no command is supplied. Evidence: `exec_redirections_persist_across_lists_and_nested_execution`, `exec_stdin_redirect_changes_the_input_for_commands_and_stdin_scripts`. **Verified for the named cases (B).**
- [ ] **SH-388.** Apply the documented outcomes for failed replacement in interactive, subshell, and noninteractive environments. Evidence: `exec_failure_terminates_only_its_noninteractive_environment`, `interactive_exec_keeps_earlier_redirect_after_later_failure`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-389.** Check missing versus non-executable command statuses. Evidence: `exec_errors_distinguish_missing_and_nonexecutable_programs`. **Verified for the named cases (B).**
- [x] **SH-390.** Audit inheritance of descriptors opened by `exec`. Evidence: `exec_redirections_persist_across_lists_and_nested_execution`, `foreground_child_inherits_descriptor_nine`. **Verified for the named cases (B).**

## [`exit`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#exit)

- [x] **SH-391.** Exit with the supplied status or the last command's status as specified. Evidence: `command_status_streams_arguments_and_side_effects`, `path_lookup_preserves_arguments_exports_redirections_and_status`, `exit_without_operands_in_an_exit_trap_uses_the_pretrap_status`. **Verified for the named cases (B).**
- [x] **SH-392.** Handle operand range and invalid operands according to the specification. Evidence: `exit_operands_in_the_byte_range_produce_normal_wait_statuses` checks explicit 0 and 255 and an explicit 128+signal operand, all as normal wait statuses. The shell uses 128+signal, not a mapping above 256; other operand forms listed as unspecified are not counted as requirements. (`b964da7`) **Verified for the named cases (B).**
- [x] **SH-393.** Run the EXIT trap at the prescribed point without recursing from an exit in that trap. Evidence: `exit_without_operands_in_an_exit_trap_uses_the_pretrap_status`, `exit_traps_run_in_the_final_environment_and_reset_in_workers`. **Verified for the named cases (B).**
- [x] **SH-394.** Check how exit in a subshell differs from exiting the parent. Evidence: `parenthesized_group_isolates_state_and_exit`. **Verified for the named cases (B).**

## [`export`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#export)

- [x] **SH-395.** Mark named variables for inclusion in later child environments. Evidence: `export_p_round_trips_set_and_unset_exports`, `scalar_assignments_and_exports_preserve_native_values`. **Verified for the named cases (B).**
- [x] **SH-396.** Assign `name=word` in the declaration context and keep empty distinct from unset. Evidence: `export_p_round_trips_set_and_unset_exports`. **Verified for the named cases (B).**
- [x] **SH-397.** Preserve the export attribute when a value is subsequently assigned. Evidence: `export_p_round_trips_set_and_unset_exports`. **Verified for the named cases (B).**
- [x] **SH-398.** Emit the `-p` set-value form. Evidence: `export_p_round_trips_native_bytes_to_child_environment`, `export_p_round_trips_set_and_unset_exports`. **Verified for the named cases (B).**
- [x] **SH-399.** Emit the `-p` name-only form for unset exported variables. Evidence: `export_p_round_trips_set_and_unset_exports`. **Verified for the named cases (B).**
- [x] **SH-400.** Replay listing output and test the readonly/intervening-assignment exceptions. Evidence: `readonly_and_export_replay_respect_existing_destination_values`, `export_p_round_trips_native_bytes_to_child_environment`. **Verified for the named cases (B).**

## [`readonly`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#readonly)

- [x] **SH-401.** Prevent assignments to readonly variables. Evidence: `readonly_preserves_values_across_assignment_unset_and_export`, `readonly_rejects_indirect_writes_and_does_not_leak_a_function_local`. **Verified for the named cases (B).**
- [x] **SH-402.** Prevent `unset` of readonly variables. Evidence: `readonly_preserves_values_across_assignment_unset_and_export`, `readonly_p_round_trips_native_empty_and_unset_values`. **Verified for the named cases (B).**
- [x] **SH-403.** Recognize `name=word` in declaration context. Evidence: `readonly_preserves_values_across_assignment_unset_and_export`. **Verified for the named cases (B).**
- [x] **SH-404.** Mark an unset name readonly without assigning an empty value. Evidence: `readonly_p_round_trips_native_empty_and_unset_values`. **Verified for the named cases (B).**
- [x] **SH-405.** Emit and replay valued and unset `-p` forms, subject to destination restrictions. Evidence: `readonly_and_export_replay_respect_existing_destination_values`, `readonly_p_round_trips_native_empty_and_unset_values`. **Verified for the named cases (B).**

## [`return`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#return)

- [x] **SH-406.** Stop the current function and resume its caller. Evidence: `return_unwinds_only_the_innermost_sourced_file_or_function`. **Verified for the named cases (B).**
- [x] **SH-407.** Stop a currently sourced dot script in the specified context. Evidence: `return_unwinds_only_the_innermost_sourced_file_or_function`. **Verified for the named cases (B).**
- [x] **SH-408.** Use the explicit or inherited return status, including a return in a trap. Evidence: `return_unwinds_only_the_innermost_sourced_file_or_function`, `return_in_a_signal_trap_keeps_explicit_or_pretrap_status`, `function_called_from_a_trap_uses_its_own_status_on_return`. **Verified for the named cases (B).**
- [ ] **SH-409.** Check operand restrictions and unspecified contexts separately. Evidence: `ignored_loop_and_return_contexts_have_documented_nonzero_diagnostics`, `return_unwinds_only_the_innermost_sourced_file_or_function`. **Named fixtures passed (B); full row not dispositioned.**

## [`set`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#set)

- [x] **SH-410.** List set scalar variables for replay with bare `set`. Evidence: `set_listing_preserves_empty_values_and_trailing_whitespace`, `set_listing_does_not_execute_literal_shell_syntax`, `set_listing_round_trips_non_utf8_values`. **Verified for the named cases (B).**
- [ ] **SH-411.** Order listed names using locale collation. Evidence: `set_listing_orders_names_by_lc_collate`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-412.** List current options with bare `-o`. Evidence: `option_listing_reports_state_and_replays_without_resetting_arguments`. **Verified for the named cases (B).**
- [x] **SH-413.** Emit reusable option-setting commands with bare `+o`. Evidence: `option_listing_reports_state_and_replays_without_resetting_arguments`. **Verified for the named cases (B).**
- [x] **SH-414.** Check leading `+` and option termination, including `--` clearing positional parameters when no arguments follow. Evidence: `option_listing_reports_state_and_replays_without_resetting_arguments`, `set_replaces_and_clears_positionals_without_changing_the_shell_name`. **Verified for the named cases (B).**
- [x] **SH-415.** Set positional parameters without changing `$0`. Evidence: `set_replaces_and_clears_positionals_without_changing_the_shell_name`. **Verified for the named cases (B).**
- [x] **SH-416.** Check `allexport` for persistent versus scoped assignments. Evidence: `allexport_marks_assignments_in_their_own_execution_environment`. **Verified for the named cases (B).**
- [x] **SH-417.** Check `errexit` for unhandled failures. Evidence: `errexit_checks_the_final_and_or_command_and_can_be_disabled`. **Verified for the named cases (B).**
- [x] **SH-418.** Check `errexit` exceptions for condition lists, nonfinal AND-OR commands, negation, and pipeline stages. Evidence: `errexit_uses_pipeline_status_and_respects_tested_lists`, `errexit_checks_the_final_and_or_command_and_can_be_disabled`. **Verified for the named cases (B).**
- [x] **SH-419.** Check propagation and exceptions for compound commands and subshells under `errexit`. Evidence: `errexit_checks_the_final_and_or_command_and_can_be_disabled`, `errexit_uses_pipeline_status_and_respects_tested_lists`. **Verified for the named cases (B).**
- [x] **SH-420.** Check `noclobber` against the redirection rules. Evidence: `noclobber_rejects_existing_regular_files_but_allows_force_append_and_devices`. **Verified for the named cases (B).**
- [x] **SH-421.** Check that `noglob` leaves pattern words unexpanded. Evidence: `noglob_preserves_field_splitting_and_does_not_disable_case_patterns`. **Verified for the named cases (B).**
- [x] **SH-422.** Check `noexec` parsing without execution, including interactive latitude. Evidence: `noexec_checks_later_syntax_without_expansion_or_side_effects` verifies script behavior; `forced_interactive_shell_ignores_noexec` verifies the permitted interactive choice both at startup and after `set -n`. (`00f1857`) **Verified for the named cases (B).**
- [x] **SH-423.** Check `nounset` exceptions, diagnostic, and termination behavior. Evidence: `nounset_distinguishes_missing_values_and_stops_noninteractive_expansion`. **Verified for the named cases (B).**
- [x] **SH-424.** Check `pipefail` against the pipeline status matrix. Evidence: `pipeline_status_matrix_covers_pipefail_negation_and_stage_failures`. **Verified for the named cases (B).**
- [x] **SH-425.** Check `verbose` source input on stderr as it is read. Evidence: `verbose_echoes_each_source_line_once_across_input_modes`. **Verified for the named cases (B).**
- [x] **SH-426.** Check `xtrace` expanded commands on stderr before execution. Evidence: `xtrace_reports_expanded_commands_before_execution_and_honors_ps4`. **Verified for the named cases (B).**
- [ ] **SH-427.** Check documented handling of obsolescent `-h` separately from mandatory options. Audit: Pass (documented omission): see shell-bytes.md; the obsolescent hash-prefill option -h is not supported and remains distinct from mandatory flags.
- [x] **SH-428.** Check `$-` and option inheritance in each child environment. Evidence: `option_parameter_reflects_interactive_invocation_and_is_inherited`, `diagnostic_flags_reach_shell_workers_and_verbose_keeps_physical_continuations`. **Verified for the named cases (B).**

## [`shift`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#shift)

- [x] **SH-429.** Shift by one when no operand is supplied. Evidence: `shift_uses_default_zero_and_explicit_counts_without_changing_zero`. **Verified for the named cases (B).**
- [x] **SH-430.** Shift by zero or the specified count without changing `$0`. Evidence: `shift_uses_default_zero_and_explicit_counts_without_changing_zero`. **Verified for the named cases (B).**
- [x] **SH-431.** Check an excessive count without assuming an unspecified outcome. Evidence: `shift_errors_are_fatal_only_for_direct_noninteractive_calls`. **Verified for the named cases (B).**
- [x] **SH-432.** Check nonnumeric operands and the required status/error behavior. Evidence: `shift_errors_are_fatal_only_for_direct_noninteractive_calls`. **Verified for the named cases (B).**

## [`times`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#times)

- [x] **SH-433.** Report user and system CPU times for the shell. Evidence: `times_reports_shell_and_child_cpu_times`. **Verified for the named cases (B).**
- [x] **SH-434.** Report user and system times for completed child processes. Evidence: `times_reports_shell_and_child_cpu_times`. **Verified for the named cases (B).**
- [x] **SH-435.** Check required formatting, units, and exit status. Evidence: `times_reports_shell_and_child_cpu_times`. **Verified for the named cases (B).**

## [`trap`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#trap)

- [x] **SH-436.** Install and replace actions by the permitted signal names, with numeric conditions tracked under XSI. Evidence: `trap_rejects_unrecognized_and_uncatchable_conditions_and_can_replace_actions`. **Verified for the named cases (B).**
- [x] **SH-437.** Reset actions with `-` and ignore signals with an empty action. Evidence: `trap_listing_is_reusable_and_reset_restores_default`, `ignored_signals_survive_subshells_and_cannot_be_reset_on_noninteractive_entry`. **Verified for the named cases (B).**
- [x] **SH-438.** Check actions inherited as ignored in noninteractive shells. Evidence: `ignored_signals_survive_subshells_and_cannot_be_reset_on_noninteractive_entry`. **Verified for the named cases (B).**
- [x] **SH-439.** Check the signals that cannot be trapped or ignored. Evidence: `trap_rejects_unrecognized_and_uncatchable_conditions_and_can_replace_actions`. **Verified for the named cases (B).**
- [ ] **SH-440.** Check signal action inheritance across subshells and the stated exception. Evidence: `trap_substitutions_list_inherited_actions_until_the_first_change` verifies inherited listings in sole and multi-command substitutions, default actions in the worker, and the transition after a change. The optional lexical shortcut is not used. See also `ignored_signals_survive_subshells_and_cannot_be_reset_on_noninteractive_entry`. macOS arm64 (`2609d8a`). **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-441.** Evaluate actions and preserve prior `$?` as specified. Evidence: `trapped_signal_runs_after_foreground_completion_and_interrupts_wait`. **Verified for the named cases (B).**
- [x] **SH-442.** Run EXIT in the correct environment on normal termination; record latitude on signal exits. Evidence: `exit_traps_run_in_the_final_environment_and_reset_in_workers`, `exit_trap_runs_on_stdin_eof_and_named_script_errors`. **Verified for the named cases (B).**
- [x] **SH-443.** List traps with the required quoting, names, and replay semantics. Evidence: `trap_listing_is_reusable_and_reset_restores_default`. **Verified for the named cases (B).**
- [x] **SH-444.** Test unsupported signal operands and diagnostics independently from signal delivery. Evidence: `trap_rejects_unrecognized_and_uncatchable_conditions_and_can_replace_actions`. **Verified for the named cases (B).**

## [`unset`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#unset)

- [x] **SH-445.** Remove a variable and its attributes with `-v`. Evidence: `unset_selects_variable_or_function_without_touching_the_other_namespace`, `unset_without_options_keeps_functions_and_removes_export_attributes`. **Verified for the named cases (B).**
- [x] **SH-446.** Remove a function with `-f`. Evidence: `unset_selects_variable_or_function_without_touching_the_other_namespace`. **Verified for the named cases (B).**
- [x] **SH-447.** Audit default operand resolution where both kinds of names exist. Evidence: `unset_without_options_keeps_functions_and_removes_export_attributes`. **Verified for the named cases (B).**
- [x] **SH-448.** Treat absent names and readonly variables as specified. Evidence: `unset_selects_variable_or_function_without_touching_the_other_namespace`, `readonly_p_round_trips_native_empty_and_unset_values`. **Verified for the named cases (B).**
- [ ] **SH-449.** Audit special-variable behavior after `unset`. Issue 8 has no blanket list in the `unset` clause; the individual feature clauses control subsequent use. Verified value and export-attribute removal, including inherited values, and the zledsh-specific `OPTIND` restart (`c580fc4`). Documented `IFS` and local lookup/prompt fallbacks separately from unspecified outcomes. Automatic `LINENO` remains tracked under UP.

## [`sh` — Invocation and input](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html#tag_20_110_03)

- [x] **SH-450.** Execute file, command-string, and stdin input in their declared modes. Evidence: `continued_and_or_operators_work_in_each_input_mode`. **Verified (A).**
- [x] **SH-451.** Implement `-c` operand mapping, including absence of command name and arguments. Evidence: `invocation_modes_respect_operand_and_stdin_boundaries`. **Verified (A).**
- [x] **SH-452.** Do not read shell commands from stdin in `-c` mode. Evidence: `invocation_modes_respect_operand_and_stdin_boundaries`. **Verified (A).**
- [x] **SH-453.** Read commands from stdin with `-s` and map remaining operands correctly. Evidence: `s_flag_reads_commands_from_stdin_and_treats_operands_as_arguments`. **Verified (A).**
- [x] **SH-454.** Assume `-s` when the command has no `-c` or operands. Evidence: `parser_and_read_take_turns_consuming_the_same_pipe`. **Verified (A).**
- [ ] **SH-455.** Accept applicable `set` options with `-` and `+` at invocation. Evidence: `invocation_plus_and_minus_options_update_flags_and_pipeline_status`, `noglob_can_be_enabled_at_invocation`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-456.** Check `-o` and `+o` with option operands; do not require unspecified operand-less invocation behavior. Evidence: `invocation_plus_and_minus_options_update_flags_and_pipeline_status`. **Verified for the named cases (B).**
- [x] **SH-457.** Ensure scripts and utilities reading shared stdin see the correct remaining bytes. Evidence: `external_program_can_read_the_next_line_of_a_pipe`, `parser_and_read_take_turns_consuming_the_same_pipe`. **Verified (A).**
- [x] **SH-458.** Check stdin end-of-input and continuation of incomplete input. Evidence: `stdin_flushes_a_final_token_but_rejects_unfinished_constructs`. **Verified (A).**
- [ ] **SH-459.** Check input-file NUL and encoding constraints separately from scalar byte values. Audit: Pass: script_source_rejects_nul_and_invalid_utf8_before_execution distinguishes source from native scalar values; scalar_assignments_and_exports_preserve_native_values tests the latter.
- [x] **SH-460.** Check `-i` and automatic interactive classification using stdin and stderr independently. Verified neither, each alone, and both on real PTYs, forced mode and named/`-c` invocation (`229d64b`). **Verified (A).** Recheck: `interactivity_depends_on_input_source_and_both_terminal_descriptors_unless_forced`.
- [ ] **SH-461.** Audit real/effective identity mismatch for interactive invocation and startup input. Linux child fixtures verified independent UID and GID mismatches with an unprivileged effective identity; `-i` still runs but skips both rc files and `ENV`. Matching IDs load all three (`229d64b`).
- [x] **SH-462.** Check command-file search, unreadable files, and no-execute-bit cases against OPERANDS. Verified cwd and slash forms, mode 0600, real EACCES, and the permitted choice not to search PATH (`229d64b`). **Verified (A).** Recheck: `command_file_lookup_prefers_cwd_and_requires_read_not_execute_permission`.
- [x] **SH-463.** Accept shell input with unlimited line lengths and permitted input file types. Verified a 256 KiB physical line via regular file, symlink, named FIFO and stream socket; also terminal, pipe, `/dev/null` and directory read failure across the input suites. Tested representative OS-supported streams, not every device (`229d64b`). **Verified (A).** Recheck: `reads_long_lines_from_regular_files_fifos_and_stream_sockets`.
- [x] **SH-464.** Check pathname expansion for large files and document the permitted redirection offset limit. Sparse-file glob and append succeeded past 4 GiB; README documents host `off_t`, filesystem and resource limits (`229d64b`). **Verified (A).** Recheck: `pathname_expansion_and_append_work_past_the_32_bit_offset_boundary`.
- [ ] **SH-465.** Check environment variable defaults and startup restrictions. Verified clean PWD, default PATH and prompt/trace prefixes, expanded `ENV`, noninteractive exclusion, unreadable and malformed startup files, and identity restrictions. Existing locale/IFS cases cover their defaults; optional history, mail, FCEDIT and XSI catalogs remain tracked separately (`229d64b`).
- [x] **SH-466.** Check prompt and diagnostic placement on stderr and stdout only when required. Separate streams verify parameter-expanded PS1/PS2/PS4 and diagnostics, with only command output on stdout (`229d64b`). **Verified (A).** Recheck: `prompts_trace_and_diagnostics_are_separate_from_command_output`.
- [ ] **SH-467.** Check command-file-not-found status 127 and remaining `sh` exit statuses. Verified open-denied in 1–125, fatal read 128, normal last status, and fixed empty `-ic` status; existing ENOEXEC regressions cover 126 for rejected executable data and native shell re-invocation for text (`39e9530`, `b7a8af4`, `229d64b`).
- [ ] **SH-468.** Check `sh` consequences of errors against §2.8.1: the matrix pairs utility/error category with interactive and batch modes for `-c`, stdin, and named scripts. Existing fatal command-read test checks both modes and the EXIT trap (`229d64b`).

## [`sh` — Operand edge cases](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html#tag_20_110_05)

- [x] **SH-469.** Accept and ignore a lone `-` as the first operand, subject to the specification's exclusions. Evidence: `invocation_modes_respect_operand_and_stdin_boundaries`. **Verified (A).**
- [x] **SH-470.** Use the literal slash-containing command-file operand without PATH search. Evidence: `named_script_with_slash_preserves_operand_spelling`. **Verified (A).**
- [x] **SH-471.** Read a slashless command file from the working directory before any optional executable PATH search. Evidence: `named_script_preserves_arguments_and_separates_commands_from_stdin`. **Verified (A).**
- [x] **SH-472.** Do not require execute permission for the directly read command file. Evidence: `named_script_preserves_arguments_and_separates_commands_from_stdin`. **Verified (A).**
- [x] **SH-473.** Set `$0` to the command-file operand in file mode. Evidence: `named_script_preserves_arguments_and_separates_commands_from_stdin`, `named_script_with_slash_preserves_operand_spelling`. **Verified (A).**
- [x] **SH-474.** Use invocation argument zero when neither command filename nor command name supplies it. Evidence: `invocation_modes_respect_operand_and_stdin_boundaries`. **Verified (A).**
- [x] **SH-475.** Exit with zero for an empty `-c` command string. Evidence: `invocation_modes_respect_operand_and_stdin_boundaries`. **Verified (A).**

## [`sh` — Shared stdin](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html#tag_20_110_06)

- [x] **SH-476.** Leave stdin positioned immediately after the command before invoking a utility that also reads from it. Evidence: `external_program_can_read_the_next_line_of_a_pipe`, `parser_and_read_take_turns_consuming_the_same_pipe`. **Verified (A).**
- [x] **SH-477.** Allow input not consumed by that utility to remain available for the shell. Evidence: `external_program_can_read_the_next_line_of_a_pipe`. **Verified (A).**
- [x] **SH-478.** Document the unspecified stdin consumer for an asynchronously started command in an interactive shell. Audit: Pass (documentation): shell-signals.md records the unspecified consumer convention and zledsh's background stdin policy. **Unspecified (Issue 8).**
- [x] **SH-479.** Enable blocking reads on a nonblocking FIFO or terminal stdin and leave that flag in effect. Evidence: `stdin_mode_clears_nonblocking_on_an_empty_fifo` and `terminal_stdin_stays_blocking_after_each_invocation_mode` verify blocking mode, including persistence on the shared terminal description after `-s`, `-c`, and named script execution. macOS arm64 (`785f403`). **Verified (A).**

## [Intrinsic utilities and shell lookup](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap01.html#tag_18_07)

- [x] **SH-480.** Record where an ordinary standard utility is external. Test shell dispatch and environment without making its algorithms part of `zledsh`. Evidence: `path_entries_use_current_relative_and_default_lookup`, `path_lookup_preserves_arguments_exports_redirections_and_status`. **Verified for the named cases (B).**
- [ ] **SH-481.** Audit dispatch of every core intrinsic utility before PATH lookup, with the specified function precedence. Exercised the §1.7 inventory (including `fc` lookup separately from its UP features) against executable PATH collisions and same-name functions; fixed the special case where the `command` wrapper ignored a function named `command`. `kill` job-context coverage includes the current shell's non-job-control background job, subshell isolation, and a monitored pipeline group in a real PTY; selectors remain in the dedicated `kill` entry (`d172ec8`).
- [ ] **SH-482.** Audit implementation-defined additional intrinsic names and their PATH shadowing. README lists all 12 additional names; each has a collision test covering lookup, execution, function precedence, `command` bypass, and explicit pathname execution (`d172ec8`).

## [`alias`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/alias.html)

- [x] **SH-483.** Create or replace an alias with a name/value operand. Evidence: `alias_prints_each_requested_definition_even_after_a_missing_name`. **Verified for the named cases (B).**
- [x] **SH-484.** Report a single alias with reusable quoting. Evidence: `alias_queries_quote_values_for_replay_and_report_invalid_names`. **Verified for the named cases (B).**
- [x] **SH-485.** Report all aliases when requested without operands. Evidence: `alias_prints_each_requested_definition_even_after_a_missing_name`. **Verified for the named cases (B).**
- [x] **SH-486.** Report failure for unknown or invalid names without corrupting other definitions. Evidence: `alias_queries_quote_values_for_replay_and_report_invalid_names`, `alias_prints_each_requested_definition_even_after_a_missing_name`. **Verified for the named cases (B).**

## [`cd`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/cd.html)

- [x] **SH-487.** Use `HOME` with no directory operand and `OLDPWD` for `cd -`. Evidence: `cd_updates_home_and_previous_directory_and_prints_only_the_return_path`. **Verified for the named cases (B).**
- [x] **SH-488.** Use `CDPATH` only in eligible relative operand cases. Evidence: `cdpath_searches_in_order_and_failed_changes_leave_the_directory_intact`. **Verified for the named cases (B).**
- [x] **SH-489.** Check empty, relative, and absolute `CDPATH` components in order. Evidence: `cdpath_entries_and_last_mode_are_observable`. **Verified for the named cases (B).**
- [ ] **SH-490.** Implement `-L` logical path handling, including `..` and required validation. Evidence: `cd_and_pwd_distinguish_logical_and_physical_directories`, `cdpath_searches_in_order_and_failed_changes_leave_the_directory_intact`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-491.** Implement `-P` physical traversal and symlink handling. Evidence: `cd_and_pwd_distinguish_logical_and_physical_directories`. **Verified for the named cases (B).**
- [x] **SH-492.** Check the last effective option and the default mode. Evidence: `cdpath_entries_and_last_mode_are_observable`, `cd_and_pwd_distinguish_logical_and_physical_directories`. **Verified for the named cases (B).**
- [x] **SH-493.** Update `PWD` and `OLDPWD` after success; retain cwd on failure. Evidence: `cd_updates_home_and_previous_directory_and_prints_only_the_return_path`, `cdpath_searches_in_order_and_failed_changes_leave_the_directory_intact`. **Verified for the named cases (B).**
- [x] **SH-494.** Write the new directory only for specified successful cases. Evidence: `cd_updates_home_and_previous_directory_and_prints_only_the_return_path`, `cdpath_searches_in_order_and_failed_changes_leave_the_directory_intact`. **Verified for the named cases (B).**
- [x] **SH-495.** Audit unspecified behavior for empty operands and missing or empty default variables. Evidence: `cd_rejects_empty_targets_and_missing_default_variables_without_moving`. **Verified for the named cases (B).**

## [`command`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/command.html)

- [x] **SH-496.** Bypass functions for standard command execution. Evidence: `command_bypasses_a_function_and_leaves_the_definition_intact`. **Verified for the named cases (B).**
- [x] **SH-497.** Suppress special-builtin properties as specified. Evidence: `direct_special_builtin_errors_exit_noninteractive_but_command_errors_do_not`. **Verified for the named cases (B).**
- [ ] **SH-498.** Use the default standard search path with `-p`. Evidence: `command_p_uses_the_default_lookup_path_without_changing_path`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-499.** Report identification with `-v` for each command class. Evidence: `command_v_lists_each_category_and_query_failure_is_not_execution`. **Verified for the named cases (B).**
- [x] **SH-500.** Report verbose identification with `-V` for each command class. Evidence: `command_queries_identify_reserved_words_and_absolute_paths`. **Verified for the named cases (B).**
- [x] **SH-501.** Check errors and exit status for query and execution forms. Evidence: `command_v_lists_each_category_and_query_failure_is_not_execution`, `invocation_plus_and_minus_options_update_flags_and_pipeline_status`. **Verified for the named cases (B).**

## [`getopts`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/getopts.html)

- [x] **SH-502.** Use positional parameters if explicit option arguments are omitted. Evidence: `getopts_tracks_clusters_arguments_boundaries_and_reset`. **Verified for the named cases (B).**
- [x] **SH-503.** Treat an explicit argument list as the option source. Evidence: `getopts_tracks_clusters_arguments_boundaries_and_reset`, `getopts_reports_missing_and_unknown_options_in_both_modes`. **Verified for the named cases (B).**
- [x] **SH-504.** Advance `OPTIND` across grouped options and operands. Evidence: `getopts_tracks_clusters_arguments_boundaries_and_reset`. **Verified for the named cases (B).**
- [x] **SH-505.** Populate `OPTARG` for attached and separate required arguments. Evidence: `getopts_tracks_clusters_arguments_boundaries_and_reset`. **Verified for the named cases (B).**
- [x] **SH-506.** Distinguish missing arguments from unknown options in normal mode. Evidence: `getopts_reports_missing_and_unknown_options_in_both_modes`. **Verified for the named cases (B).**
- [x] **SH-507.** Use leading-colon mode for silent errors and the prescribed variable values. Evidence: `getopts_reports_missing_and_unknown_options_in_both_modes`. **Verified for the named cases (B).**
- [x] **SH-508.** Handle `--` and end of options without reading ordinary operands as flags. Evidence: `getopts_tracks_clusters_arguments_boundaries_and_reset`. **Verified for the named cases (B).**
- [x] **SH-509.** Check `OPTIND=1` reset and invocation/environment scope. Evidence: `getopts_tracks_clusters_arguments_boundaries_and_reset`. **Verified for the named cases (B).**
- [x] **SH-510.** Check no-option and error statuses independently of diagnostics. Evidence: `getopts_tracks_clusters_arguments_boundaries_and_reset`, `getopts_reports_missing_and_unknown_options_in_both_modes`. **Verified for the named cases (B).**

## [`hash`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/hash.html)

- [ ] **SH-511.** Remember locations of specified commands as required. Audit: Pass: hash_remembers_paths_and_retries_stale_entries_including_in_workers demonstrates use even when a new earlier candidate appears.
- [ ] **SH-512.** List remembered names in a permitted format. Audit: Pass: hash_remembers_paths_and_retries_stale_entries_including_in_workers checks pathname output and builtin omission.
- [ ] **SH-513.** Clear remembered entries with `-r`. Audit: Pass: hash_remembers_paths_and_retries_stale_entries_including_in_workers checks that hash -r leaves an empty list.
- [ ] **SH-514.** Invalidate locations on assignment to PATH as required. Audit: Pass: hash_remembers_paths_and_retries_stale_entries_including_in_workers verifies that even assigning PATH to its current value clears the table.
- [ ] **SH-515.** Check failed lookups and execution after a remembered command moves. Audit: Pass: hash_remembers_paths_and_retries_stale_entries_including_in_workers removes a remembered utility and executes the fallback through PATH.

## [`kill` — Shell-facing behavior](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/kill.html)

- [x] **SH-516.** Send SIGTERM when no signal is given. Evidence: `kill_is_intrinsic_and_can_signal_its_own_background_jobs` sends default TERM to a child with no `PATH` utility, waits, and checks the translated signal status. (`d664a0a`) **Verified for the named cases (B).**
- [ ] **SH-517.** Check signal-name and numeric forms, including signal zero. Evidence: `kill_is_intrinsic_and_can_signal_its_own_background_jobs` covers base `-s` case and zero; `xsi_shorthand_resolves_signal_numbers_and_keeps_negative_operand_after_double_dash` checks each XSI number and option/operand disambiguation. (`d664a0a`, `2d44fe1`) **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-518.** Check PID, process group, and end-of-options operands. Evidence: `kill_is_intrinsic_and_can_signal_its_own_background_jobs` checks numeric PID, negative process group after `--`, and delivery by shell job ID. (`d664a0a`) **Verified for the named cases (B).**
- [ ] **SH-519.** List signal names and interpret signal-derived statuses with `-l`. Evidence: `kill_is_intrinsic_and_can_signal_its_own_background_jobs` checks the name list, direct signal number, and wait status translation. (`d664a0a`) **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-520.** Check failure reporting for multiple operands and status. Evidence: `kill_is_intrinsic_and_can_signal_its_own_background_jobs` verifies the diagnostic and unsuccessful aggregate status while a later job operand still receives TERM. (`d664a0a`) **Verified for the named cases (B).**
- [ ] **SH-521.** Check job IDs in the current shell environment. Per Issue 8, a job-control job ID signals its process group even after `set +m`; a supported non-job-control job ID signals its PID despite private grouping. Verified numeric, current/previous, prefix and substring selectors; ambiguous, missing, completed and subshell cases; and monitored pipeline delivery in a real PTY (`ba534d5`).

## [`read`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/read.html)

- [x] **SH-522.** Read one logical line from stdin in the current environment. Evidence: `parser_and_read_take_turns_consuming_the_same_pipe`. **Verified for the named cases (B).**
- [x] **SH-523.** Recognize a custom delimiter with `-d`, including the empty operand case. Evidence: `read_d_handles_nul_and_single_byte_delimiters_without_reading_ahead`, `read_d_accepts_a_native_byte_and_leaves_the_remaining_input`. **Verified for the named cases (B).**
- [x] **SH-524.** Keep backslashes literal with `-r`. Evidence: `parser_and_read_take_turns_consuming_the_same_pipe`. **Verified for the named cases (B).**
- [x] **SH-525.** Handle escape and continuation rules when `-r` is absent. Evidence: `read_assigns_fields_and_preserves_the_unsplit_remainder`, `read_splits_with_native_latin1_ifs_and_keeps_the_remainder`, `read_with_empty_ifs_keeps_backslashes_except_line_continuations`. **Verified for the named cases (B).**
- [x] **SH-526.** Split using the required IFS behavior. Evidence: `read_splits_with_native_latin1_ifs_and_keeps_the_remainder`, `read_with_empty_ifs_keeps_backslashes_except_line_continuations`. **Verified for the named cases (B).**
- [x] **SH-527.** Assign excess fields and intervening delimiters to the last name. Evidence: `read_assigns_fields_and_preserves_the_unsplit_remainder`. **Verified for the named cases (B).**
- [x] **SH-528.** Assign empty values to leftover names. Evidence: `read_assigns_fields_and_preserves_the_unsplit_remainder`. **Verified for the named cases (B).**
- [ ] **SH-529.** Distinguish end-of-file from input error and check incomplete final input. Evidence: `read_in_command_mode_keeps_partial_input_but_returns_failure_at_eof`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-530.** Check continuation prompts in the prescribed interactive contexts. Audit: Pass: read_prompts_for_an_escaped_terminal_newline exercises PS2 on a backslash continuation; the read implementation limits prompts to an interactive terminal input.
- [x] **SH-531.** Report invalid names and assignment failures without consuming unrelated input beyond the read boundary. Evidence: `read_rejects_invalid_names_without_consuming_stdin` checks no initial assignment or read; `read_keeps_prior_assignments_when_a_later_name_is_readonly` checks the previous assignment, diagnostic, and next record. (`9ade824`) **Verified for the named cases (B).**
- [x] **SH-532.** Stop field splitting after one fewer field than the number of names. Evidence: `read_assigns_fields_and_preserves_the_unsplit_remainder`, `read_splits_with_native_latin1_ifs_and_keeps_the_remainder`. **Verified for the named cases (B).**
- [x] **SH-533.** Trim only leading and trailing IFS whitespace from the unsplit remainder. Evidence: `read_single_name_keeps_the_unsplit_inner_delimiters`. **Verified for the named cases (B).**
- [x] **SH-534.** Test the single-name case independently of multiple variable assignment. Evidence: `read_single_name_keeps_the_unsplit_inner_delimiters`. **Verified for the named cases (B).**
- [x] **SH-535.** Assign the partial final line on EOF and return 1. Evidence: `read_in_command_mode_keeps_partial_input_but_returns_failure_at_eof`. **Verified for the named cases (B).**
- [x] **SH-536.** Return greater than 1 on assignment failure, preserving previous successful variable assignments. Evidence: `read_keeps_prior_assignments_when_a_later_name_is_readonly`. **Verified for the named cases (B).**
- [x] **SH-537.** Do not leak assignments from subshell or separate utility execution. Evidence: `compound_and_function_stages_inherit_pipes_but_isolate_state`. **Verified for the named cases (B).**
- [ ] **SH-538.** Treat a read into `IFS` and locale-changing assignments during a read under their stated unspecified rules. Audit: Pass (documented policy): read captures IFS before assigning destination names and resolves delimiters before assignments change locale; Issue 8 leaves these special-variable cases unspecified.

## [`ulimit`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/ulimit.html)

- [x] **SH-539.** Read the current file size limit with no limit operand. Evidence: `ulimit_reports_and_changes_process_local_limits`. **Verified for the named cases (B).**
- [x] **SH-540.** Report unlimited distinctly. Evidence: `base_ulimit_queries_match_kernel_units_and_all_lists_the_resources`, `ulimit_unlimited_and_boundaries_follow_the_inherited_hard_limit`. **Verified for the named cases (B).**
- [x] **SH-541.** Set a supported finite limit with the specified units. Evidence: `ulimit_reports_and_changes_process_local_limits`, `ulimit_rejects_a_raise_above_the_hard_limit_without_changing_it`. **Verified for the named cases (B).**
- [x] **SH-542.** Handle privilege/range failures without corrupting shell state. Evidence: `ulimit_rejects_a_raise_above_the_hard_limit_without_changing_it`. **Verified for the named cases (B).**
- [ ] **SH-543.** Keep the XSI CPU-time option separate from the base requirements. Evidence: `xsi_ulimit_cpu_time_uses_seconds_and_respects_soft_and_hard_selection`. **Named fixtures passed (B); full row not dispositioned.**

## [`umask`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/umask.html)

- [x] **SH-544.** Show the current mask with no operand. Evidence: `umask_numeric_and_symbolic_query_can_restore_the_permissions`. **Verified for the named cases (B).**
- [x] **SH-545.** Set the mask with an octal operand. Evidence: `umask_applies_to_builtins_and_children_without_leaking_from_subshells`. **Verified for the named cases (B).**
- [x] **SH-546.** Apply symbolic changes with the required permission semantics. Evidence: `umask_numeric_and_symbolic_query_can_restore_the_permissions`. **Verified for the named cases (B).**
- [x] **SH-547.** Report symbolic form with `-S` for replay. Evidence: `umask_numeric_and_symbolic_query_can_restore_the_permissions`. **Verified for the named cases (B).**
- [x] **SH-548.** Keep changes scoped to the shell execution environment and its launched utilities. Evidence: `umask_applies_to_builtins_and_children_without_leaking_from_subshells`. **Verified for the named cases (B).**

## [`unalias`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/unalias.html)

- [x] **SH-549.** Remove each requested alias and test unknown names. Evidence: `unalias_processes_every_operand_even_after_a_missing_name`. **Verified for the named cases (B).**
- [x] **SH-550.** Remove all aliases with `-a`. Evidence: `unalias_processes_every_operand_even_after_a_missing_name`. **Verified for the named cases (B).**
- [x] **SH-551.** Check when removal becomes visible to token recognition. Evidence: `unalias_visibility_changes_after_the_complete_command`. **Verified for the named cases (B).**

## [`wait`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/wait.html)

- [x] **SH-552.** Wait for all known processes when invoked without operands. Evidence: `wait_without_operands_reaps_known_children_and_unknown_pid_is_127`. **Verified for the named cases (B).**
- [x] **SH-553.** Wait for selected process IDs and return the last requested status. Evidence: `wait_collects_each_operand_and_returns_the_last_status`. **Verified for the named cases (B).**
- [x] **SH-554.** Return the specified status for unknown process IDs. Evidence: `wait_without_operands_reaps_known_children_and_unknown_pid_is_127`. **Verified for the named cases (B).**
- [x] **SH-555.** Keep known process IDs scoped to the current shell environment. Evidence: `wait_process_ids_are_not_known_in_a_subshell`. **Verified for the named cases (B).**
- [x] **SH-556.** Interrupt a wait when a caught signal requires it and preserve the job for a later wait. Evidence: `trapped_signal_runs_after_foreground_completion_and_interrupts_wait`. **Verified for the named cases (B).**
- [ ] **SH-557.** Retain or discard statuses at the prescribed boundaries and limits. Exercised the production CHILD_MAX eviction path at reduced capacity: older completed statuses expire, newer completed statuses and older live children remain waitable, and consumption does not change `$!`. Verified retention without reading `$!` when a background job number is available, reciprocal PID/job-ID removal, and `wait` with no operands discarding all statuses (`bf8aec6`).
- [ ] **SH-558.** Check job IDs for `wait` in the current shell. Verified numeric, prefix and substring operands, ambiguous and missing IDs, parent/subshell/substitution/asynchronous scope, and waiting by job ID for a monitored pipeline after `set +m`. Current/previous forms use the shared job selector, covered by job-control and `kill` tests (`bf8aec6`).

## [XBD — Environment variables](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap08.html)

- [ ] **SH-559.** Check PATH search rules and locale category precedence cited by the shell pages. Evidence: `path_entries_use_current_relative_and_default_lookup`, `field_splitting_selects_lc_all_then_ctype_then_lang`. **Named fixtures passed (B); full row not dispositioned.**
- [x] **SH-560.** Check portable variable names and exported environment representation, including empty versus unset and non-NUL bytes. Evidence: `inherited_exported_values_are_updated_but_invalid_names_are_not_shell_names`, `export_p_round_trips_native_bytes_to_child_environment`, `export_p_round_trips_set_and_unset_exports`. **Verified for the named cases (B).**

## [XBD — Locale](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap07.html)

- [ ] **SH-561.** Check the requirements that shells inherit for LC_CTYPE classification and LC_COLLATE ordering. Evidence: `locale_selects_character_matching_with_lc_all_precedence`, `pathname_order_follows_collation_category`, `set_listing_orders_names_by_lc_collate`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-562.** Keep regular expression rules separate from shell pattern notation unless a referenced clause requires the connection. Evidence: `case_patterns_match_text_without_pathname_rules`, `double_brackets_support_numeric_comparisons_regex_and_pipeline_status`. **Named fixtures passed (B); full row not dispositioned.**

## [System Interfaces — Shell-facing integration](https://pubs.opengroup.org/onlinepubs/9799919799/functions/exec.html)

- [ ] **SH-563.** Check observable process-image replacement, argument/environment transfer, and failure mapping referenced by shell execution. Evidence: `exec_replaces_name_argument_vector_and_wait_status`, `path_lookup_preserves_arguments_exports_redirections_and_status`, `distinguishes_missing_and_unexecutable_commands`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-564.** Do not treat implementation of libc interfaces such as `system()` or `popen()` as a `zledsh` deliverable. Audit: Pass (scope): zledsh ships an executable and uses OS library interfaces; libc system()/popen() are outside this shell deliverable.

## [`sh` — Signal dispositions](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html#tag_20_110_09)

- [ ] **SH-565.** Check that `trap` can override the listed actions when allowed. Evidence: `trapped_signal_runs_after_foreground_completion_and_interrupts_wait`, `ignored_signals_survive_subshells_and_cannot_be_reset_on_noninteractive_entry`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-566.** Check standard noninteractive signal actions. Verified default termination and inherited ignore for INT, QUIT, TERM, HUP, and PIPE. Restored the actual inherited SIGPIPE disposition after Rust runtime startup (`a8d3ea5`).
- [ ] **SH-567.** Check SIGINT outside interactive line editing. Verified that the shell continues in forced-interactive commands and while a foreground child runs. A PTY also verifies signal-driven draft cancellation through the terminal relay (`a8d3ea5`).
- [ ] **SH-568.** Ignore SIGQUIT and SIGTERM in the specified interactive context. Verified interactive defaults before startup commands and during execution, child behavior, and an explicit TERM trap delivered through the relay (`a8d3ea5`).
- [ ] **SH-569.** Check SIGTTIN, SIGTTOU, and SIGTSTP in monitor mode. Verified all three are ignored by the interactive shell, separately from child stops and terminal handoff (`a8d3ea5`).
- [ ] **SH-570.** Document permitted non-monitor job-control signal behavior. The README records and tests the choice to keep all three shell-only ignores under `set +m` (`a8d3ea5`).

## [`sh` — Exit-status rows](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html#tag_20_110_14)

- [x] **SH-571.** Check status zero for blank or comment-only scripts. Evidence: `invocation_modes_respect_operand_and_stdin_boundaries`. **Verified (A).** Recheck: `blank_or_comment_only_scripts_do_not_inherit_startup_failure_status` covers named and `-c` scripts (A), and forced interactivity on non-terminal stdin (B); this row does not assess terminal prompt sessions.
- [x] **SH-572.** Check the 1–125 range for applicable noninteractive shell errors. Evidence: `syntax_expansion_and_assignment_fail_at_their_distinct_boundaries`, `failed_input_redirect_skips_the_command_and_leaves_input_intact`. **Verified for the named cases (B).**
- [x] **SH-573.** Check 126 for data rejected by the ENOEXEC script heuristic. Evidence: `executable_data_and_missing_interpreters_do_not_fall_back_to_scripts`. The fallback for scripts is tested separately. **Verified for the named cases (B).**
- [x] **SH-574.** Check the 127 noninteractive missing-command-file row. Evidence: `missing_named_script_fails_without_reading_stdin_as_commands`. **Verified (A).**
- [x] **SH-575.** Check status 128 for unrecoverable reads of the shell command stream, excluding dot operands. Evidence: `unrecoverable_command_stream_read_error_returns_128`. **Verified (A).**
- [x] **SH-576.** Check normal termination with the previous command's status. Evidence: `pipeline_status_is_the_last_stage_status`, `compound_commands_report_selected_body_status_or_zero`. **Verified for the named cases (B).**
- [x] **SH-577.** Check the parent's wait status when the final command executes without a fork. Evidence: `exec_replaces_name_argument_vector_and_wait_status`. **Verified (A).**

## [`ulimit` — Resource and option matrix](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/ulimit.html)

- [ ] **SH-578.** Check `-H` querying and setting hard limits. Evidence: `base_ulimit_queries_match_kernel_units_and_all_lists_the_resources`, `ulimit_rejects_a_raise_above_the_hard_limit_without_changing_it`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-579.** Check `-S` querying and setting soft limits. Evidence: `base_ulimit_queries_match_kernel_units_and_all_lists_the_resources`, `ulimit_reports_and_changes_process_local_limits`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-580.** Check `-a` coverage and formatting. Evidence: `base_ulimit_queries_match_kernel_units_and_all_lists_the_resources`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-581.** Check `-c` for core size in 512-byte units. Evidence: `base_ulimit_queries_match_kernel_units_and_all_lists_the_resources`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-582.** Check `-d` for data size in 1024-byte units. Evidence: `base_ulimit_queries_match_kernel_units_and_all_lists_the_resources`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-583.** Check `-f` for file size in 512-byte units. Evidence: `ulimit_reports_and_changes_process_local_limits`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-584.** Check `-n` for descriptor counts. Evidence: `base_ulimit_queries_match_kernel_units_and_all_lists_the_resources`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-585.** Check `-s` for stack size in 1024-byte units. Evidence: `base_ulimit_queries_match_kernel_units_and_all_lists_the_resources`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-586.** Check `-v` for address space in 1024-byte units. Evidence: `base_ulimit_queries_match_kernel_units_and_all_lists_the_resources`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-587.** Check the default resource and the distinct default hard/soft behavior for query and assignment. Evidence: `base_ulimit_queries_match_kernel_units_and_all_lists_the_resources`, `ulimit_rejects_a_raise_above_the_hard_limit_without_changing_it`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-588.** Check numeric bounds and the supported spelling for an unlimited limit. Evidence: `ulimit_unlimited_and_boundaries_follow_the_inherited_hard_limit`, `ulimit_reports_and_changes_process_local_limits`. **Named fixtures passed (B); full row not dispositioned.**
- [ ] **SH-589.** Check allowed ordering, repeated options, and the limit operand. Verified separate `-H`/`-S` ordering and repetition, decimal operands and `--`, and the documented zledsh choices for grouped flags, combined selectors, and multiple/repeated resources; checked resource units, unlimited values and rejected raises with existing tests. CPU time (`-t`) remains XSI (`dfb4526`).

## [XBD — Utility Syntax Guidelines](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap12.html#tag_12_02)

- [ ] **SH-590.** Audit supported option spelling, grouping, option arguments, ordering, repetition, and `--` for the native shell utilities. Fixed attached arguments, grouped named invocation options, and missing end markers; focused syntax and PTY regressions cover the changed forms (`6b2aa49`).
- [ ] **SH-591.** Record utility-specific exceptions and XCU §1.4 defaults in `docs/utility-syntax.md`. The document separates optional profiles, special builtins exempt from the default delimiter rule, and syntax left undefined by POSIX (`6b2aa49`).

## [XBD — Definitions](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap03.html)

- [ ] **SH-592.** Apply XBD Name (§3.216), Alias Name (§3.10), Blank (§3.45), and White Space (§§3.413–415) to fixtures. Verified portable identifiers and separate namespaces, POSIX-locale blanks versus nonblank whitespace, and default IFS. Existing locale fixtures use the host blank classification. Reviewed Job Control (§3.181), special builtins (§§3.54, 3.349), and intrinsic utilities (§3.178) against the existing PTY and dispatch audits (`5d2c375`, `d172ec8`).
- [ ] **SH-593.** Audit XBD §3.182 job IDs independently of numeric PIDs. A real PTY checks `%%`, `%+`, `%-`, `%n`, `%prefix`, and `%?substring` against separately observed process IDs, including ambiguous prefixes. Existing `wait` and `kill` cases verify scope and PID behavior independently. Fixed job labels dropping trailing nonblank whitespace, which could break substring matching (`5d2c375`).

## [XBD — Character set](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap06.html)

- [ ] **SH-594.** Audit portable character set and encoding assumptions for lexical recognition, names, quoting, and IFS. Verified portable names, locale-derived lexical blanks, and native source/quoted bytes with existing UTF-8, Latin-1 and Shift-JIS fixtures. Fixed IFS and `read` treating a Shift-JIS trail byte as a standalone delimiter or backslash (`c024650`). Documented the deliberate C/POSIX UTF-8 source fallback (not the full 256-character POSIX source model); locking-shift encodings and non-ASCII hosts were not verified.

## Supplemental requirements from the current Issue 8 text

These rows supplement, rather than renumber, the historical 594 checks. A cross-reference is evaluated at the shell boundary; it does not qualify the host's entire implementation of the interface.

### [XCU §§1.6–1.7](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap01.html#tag_18_06) and profile-gated utility pages

- [ ] **SH-595.** Distinguish a regular builtin that participates in PATH lookup from an intrinsic utility and from a special builtin; check same-name functions, explicit pathnames and `command` (SH-196, SH-197, SH-481, SH-482).
- [x] **SH-596.** [`bg`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/bg.html) utility page: **UP**. Do not exempt §2.11 terminal and job transitions or `$!` behavior when supported (SH-326–338, SH-078).
- [x] **SH-597.** [`fg`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/fg.html) utility page: **UP**. Its use in a fixture does not establish UP; keep the base handoff/continuation rules in SH-327 and SH-334.
- [x] **SH-598.** [`jobs`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/jobs.html) utility page: **UP**. Keep the base references to notification format and process-ID lifetime in SH-335, SH-336 and SH-557.
- [x] **SH-599.** [`fc`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/fc.html) utility page: **UP**. History, editor input, selection, substitution and replay are tracked in the [profile inventory](posix-portability.md#user-portability), not signed off by dispatch.
- [x] **SH-600.** [`type`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/type.html) utility page: **XSI**. `command -v`/`-V` remain separate base rows.
- [ ] **SH-601.** [XCU §1.4](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap01.html#tag_18_04): apply each utility's default input, stream and error rules only in the absence of an explicit override (SH-365, SH-366, SH-590, SH-591).

### [XCU §§2.5.3, 2.10.2 and `sh`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_05_03)

- [ ] **SH-602.** Check initial `OPTIND` in a newly invoked shell, including an inherited non-default value; explicit reset and operand processing are covered separately by SH-509.
- [ ] **SH-603.** For §2.10.2 rule 7b, distinguish a leading `=`, an unquoted `=` following a portable Name, and an `=` internal to a nested expansion; document the choice for an invalid name before `=`. SH-209 has historical classification evidence, not the complete distinction.
- [ ] **SH-604.** Check `sh -c` operand handling against [`system()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/system.html) as referenced by OPERANDS; assess only interpretation of the string, not the caller's signal masks, process creation, or encoded wait status (SH-002, SH-451, SH-475).

### XBD/host cross-references

- [ ] **SH-605.** [XBD §4.7 and §4.16](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap04.html): exercise denied access and resolution of empty paths, intermediate symlinks, and trailing slashes where the relevant shell/utility clause refers to pathname resolution (SH-128, SH-361, SH-379, SH-490).
- [ ] **SH-606.** [XBD §5](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap05.html): check required formatted output using literal bytes and fields from each native utility page, not an implementation's human-readable approximation (SH-366, SH-512, SH-519, SH-580).
- [ ] **SH-607.** [XBD `<limits.h>`](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/limits.h.html) and [`sysconf()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/sysconf.html): distinguish shell-mandated minima, `CHILD_MAX` status retention, host pathname limits and host `exec` argument limits (SH-127, SH-199, SH-490, SH-557, SH-563).
- [ ] **SH-608.** [`open()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/open.html), [`dup()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/dup.html), and [`fcntl()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/fcntl.html): distinguish descriptor-local flags from shared open-file state; check access modes, create/truncate/append effects, descriptor lifetime and clearing stdin `O_NONBLOCK` (SH-127–147, SH-347, SH-479).
- [ ] **SH-609.** [`sigaction()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/sigaction.html), [`wait()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/wait.html), [`setpgid()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/setpgid.html) and [`tcsetpgrp()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/tcsetpgrp.html): check disposition inheritance, signal/stop status and ownership transitions through shell-visible streams, status and PTYs (SH-326–342, SH-565–570).
- [ ] **SH-610.** [`read()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/read.html), [`chdir()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/chdir.html), [`getcwd()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/getcwd.html), [`umask()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/umask.html) and [`getrlimit()`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/getrlimit.html): check shell-facing EOF/error, cwd versus logical `PWD`, and limit/mask inheritance separately from host interface conformance (SH-347, SH-490, SH-529, SH-544–550, SH-578–588).
