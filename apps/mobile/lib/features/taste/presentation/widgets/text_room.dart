import 'package:material_ui/material_ui.dart';

/// How a text comes out at a width, before it is on the page. The deck needs
/// it: its cards take what the words leave.
TextPainter _laidOut(
  BuildContext context,
  String text,
  TextStyle? style,
  double width,
) => TextPainter(
  text: TextSpan(text: text, style: style),
  textDirection: Directionality.of(context),
  textScaler: MediaQuery.textScalerOf(context),
)..layout(maxWidth: width < 0 ? 0 : width);

/// The height of [text] when it wraps at [width].
double textHeight(
  BuildContext context,
  String text,
  TextStyle? style,
  double width,
) {
  final painter = _laidOut(context, text, style, width);
  final height = painter.height;
  painter.dispose();
  return height;
}

/// Whether [text] stays whole on at most [lines] lines at [width], without a
/// break in the middle of a word.
bool textFits(
  BuildContext context,
  String text,
  TextStyle? style,
  double width, {
  required int lines,
}) {
  final painter = _laidOut(context, text, style, width);
  final fits =
      painter.minIntrinsicWidth <= width &&
      painter.computeLineMetrics().length <= lines;
  painter.dispose();
  return fits;
}
