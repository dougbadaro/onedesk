import React, {useEffect, useState} from 'react';
import {
  Image,
  Keyboard,
  NativeModules,
  Platform,
  Pressable,
  ScrollView,
  StatusBar,
  StyleSheet,
  Text,
  TextInput,
  View,
  useWindowDimensions,
} from 'react-native';
import {SafeAreaProvider, SafeAreaView} from 'react-native-safe-area-context';

type OneDeskPlatform = {
  saved(): Promise<boolean>;
  forget(): Promise<boolean>;
  paste(): Promise<string | null>;
  open(invite: string, saved: boolean): Promise<string | null>;
  updates(): Promise<void>;
};

const native = NativeModules.OneDeskPlatform as OneDeskPlatform;
const iris = {
  base: '#100D15',
  panel: '#1A1422',
  raised: '#211A30',
  border: '#392E4C',
  accent: '#C8C1FF',
  primary: '#3E3282',
  text: '#F5F1F8',
  muted: '#BCB1CB',
};

function Action({
  children,
  onPress,
  primary = false,
  disabled = false,
}: {
  children: string;
  onPress: () => void;
  primary?: boolean;
  disabled?: boolean;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      disabled={disabled}
      onPress={onPress}
      style={({pressed}) => [
        styles.action,
        primary && styles.primaryAction,
        (pressed || disabled) && styles.dimmed,
      ]}>
      <Text style={[styles.actionText, primary && styles.primaryText]}>
        {children}
      </Text>
    </Pressable>
  );
}

function Home() {
  const {width, fontScale} = useWindowDimensions();
  const split = width >= 680 && (width - 72) / fontScale >= 520;
  const [invite, setInvite] = useState('');
  const [hasComputer, setHasComputer] = useState(false);
  const [opening, setOpening] = useState(false);
  const [notice, setNotice] = useState('');

  useEffect(() => {
    native.saved().then(setHasComputer, () => setNotice('Falha ao abrir o PC salvo.'));
  }, []);

  async function open(saved: boolean) {
    const value = invite.trim();
    if (!saved && !value) {
      setNotice('Cole o convite completo do OneDesk.');
      return;
    }
    Keyboard.dismiss();
    setNotice('');
    setOpening(true);
    try {
      const outcome = await native.open(value, saved);
      setNotice(outcome ?? '');
      const hasSaved = await native.saved();
      setHasComputer(hasSaved);
      if (!outcome && hasSaved) setInvite('');
    } catch {
      setNotice('Não foi possível abrir a sessão.');
    } finally {
      setOpening(false);
    }
  }

  async function paste() {
    try {
      const text = (await native.paste())?.trim();
      if (!text) {
        setNotice('Copie o convite no PC e tente novamente.');
        return;
      }
      setInvite(text.slice(0, 512));
      setNotice('');
    } catch {
      setNotice('Não foi possível ler o convite copiado.');
    }
  }

  async function forget() {
    try {
      if (await native.forget()) {
        setHasComputer(false);
        setNotice('');
        return;
      }
    } catch {
      // A mensagem também cobre falhas da plataforma.
    }
    setNotice('Não foi possível remover o PC salvo.');
  }

  return (
    <SafeAreaView style={styles.safeArea}>
      <StatusBar barStyle="light-content" />
      <ScrollView keyboardShouldPersistTaps="handled">
        <View style={[styles.page, split && styles.wide]}>
          <View style={styles.header}>
            <Image source={require('./assets/encontro.png')} style={styles.mark} />
            <Text accessibilityRole="header" style={styles.brand}>OneDesk</Text>
          </View>
          <View style={[styles.cards, split && styles.columns]}>
            <View style={[styles.card, split && styles.mainColumn]}>
              <Text accessibilityRole="header" style={styles.title}>Conectar a um PC</Text>
              <Text style={styles.body}>Inicie o compartilhamento no PC e cole o convite aqui.</Text>
              <TextInput
                accessibilityLabel="Convite do OneDesk"
                placeholder="Convite do OneDesk"
                placeholderTextColor={iris.muted}
                style={styles.input}
                value={invite}
                maxLength={512}
                autoCapitalize="none"
                autoCorrect={false}
                spellCheck={false}
                importantForAutofill="no"
                returnKeyType="go"
                onChangeText={setInvite}
                onSubmitEditing={() => { if (!opening) void open(false); }}
              />
              <Action primary disabled={opening} onPress={() => void open(false)}>Conectar</Action>
              <Action disabled={opening} onPress={() => void paste()}>Colar convite</Action>
            </View>
            <View style={[styles.cards, split && styles.sideColumn]}>
              <View style={styles.card}>
                <Text accessibilityRole="header" style={styles.section}>Computador salvo</Text>
                {hasComputer ? (
                  <>
                    <Action disabled={opening} onPress={() => void open(true)}>Reconectar</Action>
                    <Action disabled={opening} onPress={() => void forget()}>Remover PC salvo</Action>
                  </>
                ) : (
                  <Text style={styles.body}>O PC aparece aqui após a primeira conexão.</Text>
                )}
              </View>
              <View style={styles.card}>
                <Text accessibilityRole="header" style={styles.section}>Atualizações</Text>
                {Platform.OS === 'android' ? (
                  <>
                    <Text style={styles.body}>Você escolhe quando baixar e instalar.</Text>
                    <Action onPress={() => {
                      native.updates().catch(() => setNotice('Não foi possível abrir as atualizações.'));
                    }}>Gerenciar atualizações</Action>
                  </>
                ) : (
                  <Text style={styles.body}>As novas versões de teste serão disponibilizadas pelo TestFlight.</Text>
                )}
              </View>
            </View>
          </View>
          {!!notice && <Text accessibilityLiveRegion="polite" accessibilityRole="alert" style={styles.notice}>{notice}</Text>}
        </View>
      </ScrollView>
    </SafeAreaView>
  );
}

export default function App() {
  return <SafeAreaProvider><Home /></SafeAreaProvider>;
}

const styles = StyleSheet.create({
  safeArea: {flex: 1, backgroundColor: iris.base},
  page: {
    width: '100%',
    maxWidth: 552,
    alignSelf: 'center',
    paddingHorizontal: 16,
    paddingTop: 16,
    paddingBottom: 28,
    gap: 22,
  },
  wide: {maxWidth: 1016, paddingHorizontal: 28, paddingTop: 22},
  header: {flexDirection: 'row', alignItems: 'center', gap: 12},
  mark: {width: 40, height: 40, borderRadius: 12},
  brand: {color: iris.text, fontSize: 23, fontWeight: '700'},
  cards: {gap: 14},
  columns: {flexDirection: 'row', alignItems: 'flex-start', gap: 18},
  mainColumn: {flex: 1.15},
  sideColumn: {flex: 1},
  card: {
    backgroundColor: iris.panel,
    borderColor: iris.border,
    borderWidth: 1,
    borderRadius: 16,
    padding: 18,
    gap: 10,
  },
  title: {color: iris.text, fontSize: 24, fontWeight: '700'},
  section: {color: iris.text, fontSize: 19, fontWeight: '700'},
  body: {color: iris.muted, fontSize: 15},
  input: {
    color: iris.text,
    backgroundColor: iris.base,
    borderColor: iris.border,
    borderWidth: 1,
    borderRadius: 10,
    fontSize: 16,
    paddingHorizontal: 14,
    paddingVertical: 12,
    minHeight: 48,
    marginTop: 8,
  },
  action: {
    minHeight: 48,
    justifyContent: 'center',
    alignItems: 'center',
    backgroundColor: iris.raised,
    borderColor: iris.border,
    borderWidth: 1,
    borderRadius: 10,
    paddingHorizontal: 12,
    paddingVertical: 10,
  },
  primaryAction: {backgroundColor: iris.primary, borderColor: '#6B5AB2'},
  actionText: {fontSize: 15, fontWeight: '600', color: iris.accent, textAlign: 'center'},
  primaryText: {color: iris.text},
  dimmed: {opacity: 0.62},
  notice: {fontSize: 15, color: iris.accent},
});
