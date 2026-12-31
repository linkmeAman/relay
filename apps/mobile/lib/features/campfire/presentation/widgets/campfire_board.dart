import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../domain/campfire_game.dart';
import 'camp_ground.dart';
import 'camp_square.dart';

/// The board to play on. A tap changes a square, holding it sets a fire.
///
/// For the keyboard it is one stop: arrows move over it, Enter or Space is a
/// tap and F sets a fire. An arrow at the edge leads on to the next control.
/// It is never mirrored, so that two people talk about the same board.
class CampfireBoard extends StatefulWidget {
  const CampfireBoard({
    super.key,
    required this.size,
    required this.areas,
    required this.cells,
    required this.wrong,
    this.night = const ClearNight(),
    required this.side,
    required this.onTap,
    required this.onFire,
  });

  final int size;
  final List<int> areas;
  final List<FireCell> cells;

  /// Squares whose fire breaks a rule.
  final Set<int> wrong;
  final CampfireNight night;

  /// Width and height of the whole board.
  final double side;
  final ValueChanged<int> onTap;
  final ValueChanged<int> onFire;

  @override
  State<CampfireBoard> createState() => _CampfireBoardState();
}

class _CampfireBoardState extends State<CampfireBoard> {
  bool _focused = false;
  int _place = 0;

  double get _square => widget.side / widget.size;

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent) return KeyEventResult.ignored;
    final key = event.logicalKey;
    final (dx, dy) = switch (key) {
      LogicalKeyboardKey.arrowLeft => (-1, 0),
      LogicalKeyboardKey.arrowRight => (1, 0),
      LogicalKeyboardKey.arrowUp => (0, -1),
      LogicalKeyboardKey.arrowDown => (0, 1),
      _ => (0, 0),
    };
    if ((dx, dy) != (0, 0)) {
      final column = _place % widget.size + dx;
      final row = _place ~/ widget.size + dy;
      if (column < 0 ||
          row < 0 ||
          column >= widget.size ||
          row >= widget.size) {
        return KeyEventResult.ignored;
      }
      setState(() => _place = row * widget.size + column);
      _showPlace();
      return KeyEventResult.handled;
    }
    // A key held down changes a square only once.
    if (event is! KeyDownEvent) return KeyEventResult.ignored;
    if (key == LogicalKeyboardKey.keyF) {
      widget.onFire(_place);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.enter ||
        key == LogicalKeyboardKey.numpadEnter ||
        key == LogicalKeyboardKey.select ||
        key == LogicalKeyboardKey.space) {
      widget.onTap(_place);
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  /// Scrolls the square with the keyboard into view.
  void _showPlace() => context.findRenderObject()?.showOnScreen(
    rect: Rect.fromLTWH(
      _place % widget.size * _square,
      _place ~/ widget.size * _square,
      _square,
      _square,
    ),
  );

  Widget _cell(AppLocalizations l10n, int index) {
    final cell = widget.cells[index];
    final wrong = widget.wrong.contains(index);
    final baseLabel = l10n.campfireCell(
      index ~/ widget.size + 1,
      index % widget.size + 1,
      widget.areas[index] + 1,
    );
    final label = switch (widget.night) {
      RainNight(:final cells) when cells.contains(index) =>
        l10n.campfireNightCellWet(baseLabel),
      SmokeNight(:final cells) when cells.contains(index) =>
        l10n.campfireNightCellSmoking(baseLabel),
      _ => baseLabel,
    };
    return Semantics(
      key: ValueKey('campfire-$index'),
      container: true,
      button: true,
      label: label,
      value: switch (cell) {
        FireCell.empty => l10n.campfireCellEmpty,
        FireCell.mark => l10n.campfireCellMark,
        FireCell.fire when wrong => l10n.campfireCellWrong,
        FireCell.fire => l10n.campfireCellFire,
      },
      onTap: () => widget.onTap(index),
      onTapHint: l10n.campfireCellTap,
      onLongPress: () => widget.onFire(index),
      onLongPressHint: l10n.campfireCellHold,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        excludeFromSemantics: true,
        onTap: () => widget.onTap(index),
        onLongPress: () => widget.onFire(index),
        child: CampSquare(
          cell: cell,
          side: _square,
          wrong: wrong,
          focused: _focused && index == _place,
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return Semantics(
      container: true,
      explicitChildNodes: true,
      label: l10n.campfireBoard(widget.size),
      child: Focus(
        includeSemantics: false,
        onKeyEvent: _onKey,
        onFocusChange: (focused) {
          setState(() => _focused = focused);
          if (focused) _showPlace();
        },
        child: SizedBox.square(
          dimension: widget.side,
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: CampGround(
              size: widget.size,
              areas: widget.areas,
              night: widget.night,
              child: Column(
                children: [
                  for (var row = 0; row < widget.size; row++)
                    Row(
                      children: [
                        for (var column = 0; column < widget.size; column++)
                          _cell(l10n, row * widget.size + column),
                      ],
                    ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
