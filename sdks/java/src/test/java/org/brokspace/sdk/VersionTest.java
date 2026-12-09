package org.brokspace.sdk;

import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import org.junit.jupiter.api.Test;

class VersionTest {
    @Test
    void theLibraryStatesTheVersionOfThePom() throws IOException {
        assertTrue(Files.readString(Path.of("pom.xml")).contains(
                "<artifactId>brok-sdk</artifactId>\n    <version>" + BrokClient.SDK_VERSION + "</version>"));
    }
}
