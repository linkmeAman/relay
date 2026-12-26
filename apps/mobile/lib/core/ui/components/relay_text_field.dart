import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';
import 'relay_code_field.dart';

/// Labelled text input used by every form (`design/11` §2, UID-005).
///
/// Filled with `surfaceContainerLowest`, a 1 dp `outline` border at radius
/// `md`, 2 dp `primary` when focused. An error turns the border `error` and
/// adds a row with an icon and the text under the field, so the error is never
/// color alone (UID-013). Password fields get a show/hide toggle whose tooltip
/// names the action (UID-009).
class RelayTextField extends StatefulWidget {
  const RelayTextField({
    super.key,
    required this.label,
    required this.controller,
    this.helper,
    this.error,
    this.hint,
    this.prefixText,
    this.showPasswordLabel,
    this.hidePasswordLabel,
    this.obscureText = false,
    this.exactText = false,
    this.keyboardType,
    this.textInputAction,
    this.autofillHints,
    this.inputFormatters,
    this.focusNode,
    this.onChanged,
    this.onSubmitted,
    this.enabled = true,
    this.readOnly = false,
    this.minLines = 1,
    this.maxLines = 1,
    this.suffix,
    this.autofocus = false,
    this.textCapitalization = TextCapitalization.none,
    this.maxLength,
    this.showCounter = false,
  });

  final String label;
  final TextEditingController controller;
  final String? helper;
  final String? error;
  final String? hint;
  final String? prefixText;

  /// Localized tooltip of the reveal toggle (UID-009); required with
  /// [obscureText].
  final String? showPasswordLabel;
  final String? hidePasswordLabel;
  final bool obscureText;

  /// The text is sent exactly as typed; the keyboard may not correct it.
  final bool exactText;
  final TextInputType? keyboardType;
  final TextInputAction? textInputAction;
  final Iterable<String>? autofillHints;
  final List<TextInputFormatter>? inputFormatters;
  final FocusNode? focusNode;
  final ValueChanged<String>? onChanged;
  final ValueChanged<String>? onSubmitted;
  final bool enabled;

  /// Takes no typing for now, without looking disabled.
  final bool readOnly;
  final int minLines;

  /// Null grows without limit.
  final int? maxLines;

  /// A trailing control, e.g. a paste button; ignored for password fields.
  final Widget? suffix;
  final bool autofocus;
  final TextCapitalization textCapitalization;
  final int? maxLength;

  /// Shows the `n/max` counter; hidden by default even with [maxLength].
  final bool showCounter;

  @override
  State<RelayTextField> createState() => _RelayTextFieldState();
}

class _RelayTextFieldState extends State<RelayTextField> {
  /// What Flutter keeps visible around the caret by default.
  static const EdgeInsets _caretRoom = EdgeInsets.all(20);

  late bool _hidden = widget.obscureText;

  @override
  void didUpdateWidget(RelayTextField oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.error != null && oldWidget.error == null) {
      final focus = FocusManager.instance.primaryFocus;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && focus != null && focus.hasPrimaryFocus) {
          _showFocusedField(focus);
        }
      });
    }
  }

  /// A new error row pushes everything under it down, but Flutter scrolls only
  /// when the focus or the text changes. So the field being typed in, this one
  /// or one below, is shown again, once, unless the user is scrolling.
  static void _showFocusedField(FocusNode focus) {
    focus.context?.visitAncestorElements((element) {
      if (element.widget is! RelayTextField &&
          element.widget is! RelayCodeField) {
        return true;
      }
      final scroll = Scrollable.maybeOf(element)?.position;
      if (scroll?.userScrollDirection == ScrollDirection.idle) {
        element.renderObject?.showOnScreen();
      }
      return false;
    });
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final error = widget.error;
    final Widget? suffix = widget.obscureText
        ? IconButton(
            tooltip: _hidden
                ? widget.showPasswordLabel
                : widget.hidePasswordLabel,
            icon: Icon(
              _hidden ? Icons.visibility_rounded : Icons.visibility_off_rounded,
            ),
            onPressed: widget.enabled
                ? () => setState(() => _hidden = !_hidden)
                : null,
          )
        : widget.suffix;
    final exact = widget.obscureText || widget.exactText;
    final field = TextField(
      controller: widget.controller,
      focusNode: widget.focusNode,
      obscureText: _hidden,
      autocorrect: exact ? false : null,
      // Android uses a visible-password keyboard with suggestions off, losing @ or /.
      enableSuggestions:
          !widget.obscureText &&
          (!widget.exactText || widget.keyboardType != null),
      smartDashesType: exact ? SmartDashesType.disabled : null,
      smartQuotesType: exact ? SmartQuotesType.disabled : null,
      enableIMEPersonalizedLearning: !widget.obscureText,
      keyboardType: widget.keyboardType,
      textInputAction: widget.textInputAction,
      autofillHints: widget.autofillHints,
      inputFormatters: widget.inputFormatters,
      onChanged: widget.onChanged,
      onSubmitted: widget.onSubmitted,
      // Who handles "next" also moves the focus. Flutter would move it first,
      // to whatever comes after the last field, even the back arrow.
      onEditingComplete:
          widget.textInputAction == TextInputAction.next &&
              widget.onSubmitted != null
          ? widget.controller.clearComposing
          : null,
      enabled: widget.enabled,
      readOnly: widget.readOnly,
      autofocus: widget.autofocus,
      textCapitalization: widget.textCapitalization,
      minLines: widget.obscureText ? 1 : widget.minLines,
      maxLines: widget.obscureText ? 1 : widget.maxLines,
      maxLength: widget.maxLength,
      // The error row is under the field, where Flutter does not look.
      scrollPadding: error == null
          ? _caretRoom
          : _caretRoom +
                EdgeInsets.only(
                  bottom:
                      RelaySpacing.xs +
                      MediaQuery.textScalerOf(context)
                          .scale(RelaySize.fieldErrorText),
                ),
      style: theme.textTheme.bodyLarge,
      decoration: InputDecoration(
        labelText: widget.label,
        hintText: widget.hint,
        helperText: error == null ? widget.helper : null,
        helperMaxLines: 3,
        prefixText: widget.prefixText,
        suffixIcon: suffix,
        counterText: widget.maxLength != null && !widget.showCounter
            ? ''
            : null,
        // The error row below carries the text; the field keeps the border.
        error: error == null ? null : const SizedBox.shrink(),
      ),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        field,
        if (error != null)
          Padding(
            padding: const EdgeInsets.only(
              top: RelaySpacing.xs,
              left: RelaySpacing.lg,
              right: RelaySpacing.lg,
            ),
            child: Semantics(
              liveRegion: true,
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Icon(
                    Icons.error_rounded,
                    size: RelaySize.iconStatus,
                    color: scheme.error,
                  ),
                  const SizedBox(width: RelaySpacing.xs),
                  Expanded(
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
