import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/router/campfire_route.dart';

import '../../support/campfire_app.dart';

void main() {
  test('only one puzzle ID may follow /campfire', () {
    const path = '/campfire/$campfireDailyId';
    expect(isCampfirePath(path), isTrue);
    for (final invalid in [
      '/campfire',
      '/campfire/',
      '$path/more',
      '/x$path',
    ]) {
      expect(isCampfirePath(invalid), isFalse, reason: invalid);
    }
  });
}
