import 'package:flutter_test/flutter_test.dart';
import 'package:phone/main.dart';

void main() {
  test('triple', () => expect(triple(2), 6));
  testWidgets('golden', (t) async {
    await expectLater(find.byType(Object), matchesGoldenFile('a.png'));
  });
}
