import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/app_localizations.dart';
import '../motion/relay_motion.dart';
import '../motion/relay_shake.dart';
import '../tokens/relay_radius.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';
import '../tokens/relay_typography.dart';

/// The 6-digit email code entry (`design/11` §2, ADR-031).
///
/// One real, invisible [TextField] takes the input (number keyboard,
/// one-time-code autofill, digits only); [length] boxes are painted from its
/// text. Pasting or autofilling any string keeps its first [length] digits;
/// backspace always deletes the last digit. [onCompleted] fires once each
/// time the last digit arrives. An [error] outlines every box in `error`,
/// shows an icon and text row, and shakes the boxes (an instant highlight
/// under reduced motion). Screen readers get one node: [semanticsLabel] with
/// the value "3 of 6 digits entered"; the digits are never read out.
class RelayCodeField extends StatefulWidget {
  const RelayCodeField({
    super.key,
    required this.controller,
    required this.onCompleted,
    this.length = 6,
    this.error,
    this.enabled = true,
    this.autofocus = true,
    required this.semanticsLabel,
  });

  final TextEditingController controller;
  final ValueChanged<String> onCompleted;
  final int length;
  final String? error;
  final bool enabled;
  final bool autofocus;
  final String semanticsLabel;

  @override
  State<RelayCodeField> createState() => _RelayCodeFieldState();
}

class _RelayCodeFieldState extends State<RelayCodeField>
    with SingleTickerProviderStateMixin {
  final FocusNode _focus = FocusNode(debugLabel: 'RelayCodeField');
  final GlobalKey<RelayShakeState> _shake = GlobalKey<RelayShakeState>();
  late final AnimationController _caret = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1000),
  );
  late String _lastText = widget.controller.text;
  bool _completed = false;

  @override
  void initState() {
    super.initState();
    widget.controller.addListener(_onChanged);
    _focus.addListener(_onFocus);
    _completed = widget.controller.text.length >= widget.length;
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _syncCaret();
  }

  @override
  void didUpdateWidget(RelayCodeField oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.controller != widget.controller) {
      oldWidget.controller.removeListener(_onChanged);
      widget.controller.addListener(_onChanged);
      _lastText = widget.controller.text;
      _completed = widget.controller.text.length >= widget.length;
    }
    _syncCaret();
    if (widget.error != null && widget.error != oldWidget.error) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _shake.currentState?.shake();
      });
    }
  }

  @override
  void dispose() {
    widget.controller.removeListener(_onChanged);
    _focus
      ..removeListener(_onFocus)
      ..dispose();
    _caret.dispose();
    super.dispose();
  }

  void _onFocus() {
    _syncCaret();
    setState(() {});
  }

  void _syncCaret() {
    if (widget.enabled &&
        widget.controller.text.length < widget.length &&
        _focus.hasFocus &&
        !RelayMotion.reduced(context)) {
      if (!_caret.isAnimating) _caret.repeat(reverse: true);
    } else {
      _caret
        ..stop()
        ..value = 1;
    }
  }

  void _onChanged() {
    final value = widget.controller.value;
    final end = value.text.length;
    // Keep the caret at the end so backspace always removes the last digit.
    if (value.selection != TextSelection.collapsed(offset: end)) {
      widget.controller.selection = TextSelection.collapsed(offset: end);
    }
    if (value.text == _lastText) return;
    _lastText = value.text;
    _syncCaret();
    if (value.text.length >= widget.length) {
      if (!_completed) {
        _completed = true;
        widget.onCompleted(value.text.substring(0, widget.length));
      }
    } else {
      _completed = false;
    }
    setState(() {});
  }

  Future<void> _pasteCode() async {
    final data = await Clipboard.getData(Clipboard.kTextPlain);
    if (!mounted || !widget.enabled || data?.text == null) return;
    widget.controller.value = RelayCodeFormatter(widget.length)
        .formatEditUpdate(
          TextEditingValue.empty,
          TextEditingValue(text: data!.text!),
        );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final l10n = AppLocalizations.of(context);
    final text = widget.controller.text;
    final error = widget.error;

    final field = TextField(
      controller: widget.controller,
      focusNode: _focus,
      enabled: widget.enabled,
      autofocus: widget.autofocus,
      keyboardType: TextInputType.number,
      textInputAction: TextInputAction.done,
      autofillHints: const [AutofillHints.oneTimeCode],
      inputFormatters: [RelayCodeFormatter(widget.length)],
      showCursor: false,
      // Flutter scrolls to the caret, a tiny line at the top of the boxes; ask
      // for the boxes and the error row under them too (UID-011).
      scrollPadding: EdgeInsets.only(
        top: RelaySpacing.sm,
        bottom:
            RelaySize.field +
            RelaySpacing.sm +
            (error == null
                ? 0
                : MediaQuery.textScalerOf(context)
                      .scale(RelaySize.fieldErrorText)),
      ),
      enableInteractiveSelection: false,
      autocorrect: false,
      enableSuggestions: false,
      style: const TextStyle(color: Color(0x00000000), fontSize: 1),
      decoration: const InputDecoration.collapsed(
        hintText: null,
        filled: false,
        border: InputBorder.none,
      ),
    );

    final boxes = LayoutBuilder(
      builder: (context, constraints) {
        final count = widget.length;
        final roomy =
            constraints.maxWidth >=
            count * RelaySize.codeBoxWidth + (count - 1) * RelaySpacing.sm;
        final gap = roomy ? RelaySpacing.sm : RelaySpacing.xs;
        return Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            for (var i = 0; i < count; i++) ...[
              if (i > 0) SizedBox(width: gap),
              Flexible(
                child: _CodeBox(
                  digit: i < text.length ? text[i] : null,
                  active:
                      widget.enabled &&
                      _focus.hasFocus &&
                      i == text.length.clamp(0, count - 1) &&
                      text.length < count,
                  error: error != null,
                  enabled: widget.enabled,
                  caret: _caret,
                ),
              ),
            ],
          ],
        );
      },
    );

    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Semantics(
          container: true,
          textField: true,
          enabled: widget.enabled,
          focused: _focus.hasFocus,
          label: widget.semanticsLabel,
          value: l10n.a11yCodeProgress(text.length, widget.length),
          onTap: widget.enabled ? _focus.requestFocus : null,
          customSemanticsActions: widget.enabled
              ? {
                  CustomSemanticsAction(
                    label: MaterialLocalizations.of(context).pasteButtonLabel,
                  ): _pasteCode,
                }
              : null,
          excludeSemantics: true,
          child: RelayShake(
            key: _shake,
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: widget.enabled ? _focus.requestFocus : null,
              onLongPress: widget.enabled ? _pasteCode : null,
              child: Stack(
                alignment: Alignment.center,
                children: [
                  Positioned.fill(child: Opacity(opacity: 0, child: field)),
                  Center(child: boxes),
                ],
              ),
            ),
          ),
        ),
        if (error != null)
          Padding(
            padding: const EdgeInsets.only(top: RelaySpacing.sm),
            child: Semantics(
              liveRegion: true,
              child: Row(
                mainAxisAlignment: MainAxisAlignment.center,
                children: [
                  Icon(
                    Icons.error_rounded,
                    size: RelaySize.iconStatus,
                    color: scheme.error,
                  ),
                  const SizedBox(width: RelaySpacing.xs),
                  Flexible(
                    child: Text(
                      error,
                      style: theme.textTheme.bodySmall?.copyWith(
                        color: scheme.error,
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
      ],
    );
  }
}

class _CodeBox extends StatelessWidget {
  const _CodeBox({
    required this.digit,
    required this.active,
    required this.error,
    required this.enabled,
    required this.caret,
  });

  final String? digit;
  final bool active;
  final bool error;
  final bool enabled;
  final Animation<double> caret;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final Color border;
    final double width;
    if (error) {
      border = scheme.error;
      width = 2;
    } else if (active) {
      border = scheme.primary;
      width = 2;
    } else {
      border = enabled ? scheme.outline : scheme.outlineVariant;
      width = 1;
    }
    final digit = this.digit;
    return Container(
      constraints: const BoxConstraints(
        maxWidth: RelaySize.codeBoxWidth,
        minHeight: RelaySize.field,
      ),
      height: RelaySize.field,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: scheme.surfaceContainerLowest,
        borderRadius: BorderRadius.circular(RelayRadius.md),
        border: Border.all(color: border, width: width),
      ),
      child: digit != null
          ? Padding(
              padding: const EdgeInsets.symmetric(horizontal: RelaySpacing.xs),
              child: FittedBox(
                fit: BoxFit.scaleDown,
                child: Text(
                  digit,
                  style: RelayTypography.code.copyWith(
                    color: enabled
                        ? scheme.onSurface
                        : scheme.onSurface.withValues(alpha: 0.38),
                  ),
                ),
              ),
            )
          : active
          ? FadeTransition(
              opacity: caret,
              child: Container(
                key: const ValueKey('relay-code-caret'),
                width: 2,
                height: RelaySpacing.xl,
                color: scheme.primary,
              ),
            )
          : null,
    );
  }
}

/// Keeps only digits, at most [length]. A paste or autofill that carries
/// [length] digits or more replaces the field with its first [length] digits,
/// so "Your code: 482 913" becomes `482913`.
class RelayCodeFormatter extends TextInputFormatter {
  RelayCodeFormatter(this.length);

  final int length;

  static final RegExp _nonDigit = RegExp(r'\D');

  @override
  TextEditingValue formatEditUpdate(
    TextEditingValue oldValue,
    TextEditingValue newValue,
  ) {
    var digits = newValue.text.replaceAll(_nonDigit, '');
    final inserted = _insertion(oldValue, newValue).replaceAll(_nonDigit, '');
    if (inserted.length >= length) digits = inserted;
    if (digits.length > length) digits = digits.substring(0, length);
    return TextEditingValue(
      text: digits,
      selection: TextSelection.collapsed(offset: digits.length),
    );
  }

  static String _insertion(TextEditingValue oldValue, TextEditingValue next) {
    final old = oldValue.selection.isValid
        ? oldValue.selection
        : TextSelection.collapsed(offset: oldValue.text.length);
    final kept = oldValue.text.length - (old.end - old.start);
    final added = next.text.length - kept;
    if (added <= 0 || old.start > next.text.length) return '';
    final end = (old.start + added).clamp(old.start, next.text.length);
    return next.text.substring(old.start, end);
  }
}
