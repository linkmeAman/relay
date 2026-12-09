import 'relay_date_chip.dart';

/// The G2 day divider, now drawn as a [RelayDateChip] (`design/11` §5).
@Deprecated('v2: use RelayDateChip')
class RelayDateSeparator extends RelayDateChip {
  const RelayDateSeparator({super.key, required super.label});
}
