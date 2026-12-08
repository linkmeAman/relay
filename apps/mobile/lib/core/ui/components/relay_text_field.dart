import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

/// Labelled text input used by every form (UID-005). Password fields get a
/// show/hide toggle; its tooltip is the icon button's semantics label (UID-009).
class RelayTextField extends StatefulWidget {
  const RelayTextField({
    super.key,
    required this.label,
    required this.controller,
    this.helper,
    this.error,
    this.prefixText,
    this.showPasswordLabel,
    this.hidePasswordLabel,
    this.obscureText = false,
    this.keyboardType,
    this.textInputAction,
    this.autofillHints,
    this.inputFormatters,
    this.focusNode,
    this.onChanged,
    this.onSubmitted,
    this.enabled = true,
  });

  final String label;
  final TextEditingController controller;
  final String? helper;
  final String? error;
  final String? prefixText;

  /// Localized tooltip of the reveal toggle (UID-009); required with
  /// [obscureText].
  final String? showPasswordLabel;
  final String? hidePasswordLabel;
  final bool obscureText;
  final TextInputType? keyboardType;
  final TextInputAction? textInputAction;
  final Iterable<String>? autofillHints;
  final List<TextInputFormatter>? inputFormatters;
  final FocusNode? focusNode;
  final ValueChanged<String>? onChanged;
  final ValueChanged<String>? onSubmitted;
  final bool enabled;

  @override
  State<RelayTextField> createState() => _RelayTextFieldState();
}

class _RelayTextFieldState extends State<RelayTextField> {
  late bool _hidden = widget.obscureText;

  @override
  Widget build(BuildContext context) {
    return TextField(
      controller: widget.controller,
      focusNode: widget.focusNode,
      obscureText: _hidden,
      keyboardType: widget.keyboardType,
      textInputAction: widget.textInputAction,
      autofillHints: widget.autofillHints,
      inputFormatters: widget.inputFormatters,
      onChanged: widget.onChanged,
      onSubmitted: widget.onSubmitted,
      enabled: widget.enabled,
      decoration: InputDecoration(
        labelText: widget.label,
        helperText: widget.helper,
        errorText: widget.error,
        prefixText: widget.prefixText,
        suffixIcon: widget.obscureText
            ? IconButton(
                tooltip: _hidden
                    ? widget.showPasswordLabel
                    : widget.hidePasswordLabel,
                icon: Icon(
                  _hidden
                      ? Icons.visibility_outlined
                      : Icons.visibility_off_outlined,
                ),
                onPressed: widget.enabled
                    ? () => setState(() => _hidden = !_hidden)
                    : null,
              )
            : null,
      ),
    );
  }
}
